use std::{
    collections::HashMap,
    future::Future,
    hash::Hash,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use futures::{
    FutureExt as _,
    future::{BoxFuture, Shared},
};
use tracing::Instrument as _;

use crate::prelude::*;

type SharedResult<V> = std::result::Result<Arc<V>, Arc<Error>>;

struct Flight<V> {
    id: u64,
    shared: Shared<BoxFuture<'static, SharedResult<V>>>,
}

impl<V> Clone for Flight<V> {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            shared: self.shared.clone(),
        }
    }
}

/// 同じ key への同時要求を 1 回の処理に畳む。
///
/// 処理は独立した task で走らせるため、最初の要求者が cancel されても待機者は結果を受け取れる。
/// 結果は保持せず、処理の完了後に来た要求は新しい処理を始める。
/// 完了した処理は、待機者がすべて cancel されていても、task 自身が一覧から外す。
pub struct SingleFlight<K, V> {
    flights: Arc<Mutex<HashMap<K, Flight<V>>>>,
    next_id: AtomicU64,
}

/// task が終わったときに、自分の flight を一覧から外す。panic で終わったときも外す。
struct FlightCleanup<K: Eq + Hash, V> {
    flights: Arc<Mutex<HashMap<K, Flight<V>>>>,
    key: K,
    id: u64,
}

impl<K: Eq + Hash, V> Drop for FlightCleanup<K, V> {
    fn drop(&mut self) {
        let mut flights = self.flights.lock();
        if flights.get(&self.key).is_some_and(|flight| flight.id == self.id) {
            flights.remove(&self.key);
        }
    }
}

impl<K, V> SingleFlight<K, V>
where
    K: Clone + Eq + Hash + Send + 'static,
    V: Send + Sync + 'static,
{
    pub fn new() -> Self {
        Self {
            flights: Arc::new(Mutex::new(HashMap::new())),
            next_id: AtomicU64::new(0),
        }
    }

    /// 実行中の処理があればその完了を待ち、なければ `work` を始める。
    pub async fn run<F>(&self, key: K, work: F) -> Result<Arc<V>>
    where
        F: Future<Output = Result<V>> + Send + 'static,
    {
        self.run_gated(key, async { Ok(()) }, move |()| work).await
    }

    /// 実行中の処理があればその完了を待ち、なければ `gate` を待ってから `work` を始める。
    ///
    /// `gate` を待つ間にこの呼び出しが drop されたら、何も始まらない。
    /// `gate` を待つ間に同じ key の処理が始まっていたら、`gate` の結果を捨ててその処理を待つ。
    /// 同時実行数の上限を待つ要求が、切断された後に処理を始めてしまうのを防ぐために使う。
    pub async fn run_gated<G, P, F, Fut>(&self, key: K, gate: G, work: F) -> Result<Arc<V>>
    where
        G: Future<Output = Result<P>>,
        P: Send + 'static,
        F: FnOnce(P) -> Fut,
        Fut: Future<Output = Result<V>> + Send + 'static,
    {
        let running = self.flights.lock().get(&key).map(|flight| flight.shared.clone());
        let shared = match running {
            Some(shared) => shared,
            None => {
                let permit = gate.await?;
                let mut flights = self.flights.lock();
                match flights.get(&key) {
                    Some(flight) => flight.shared.clone(),
                    None => {
                        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
                        let cleanup = FlightCleanup {
                            flights: self.flights.clone(),
                            key: key.clone(),
                            id,
                        };
                        let work = work(permit);
                        // task は `flights` の lock を取って終わるため、lock を持ったまま起動して登録を済ませる。
                        // 処理は最初の呼び出し元の span の中で記録する。
                        let handle = tokio::spawn(
                            async move {
                                let _cleanup = cleanup;
                                work.await
                            }
                            .in_current_span(),
                        );
                        let shared = async move {
                            match handle.await {
                                Ok(Ok(value)) => Ok(Arc::new(value)),
                                Ok(Err(error)) => Err(Arc::new(error)),
                                Err(error) => Err(Arc::new(Error::from_error(error, ErrorKind::TaskError))),
                            }
                        }
                        .boxed()
                        .shared();
                        flights.insert(key, Flight { id, shared: shared.clone() });
                        shared
                    }
                }
            }
        };

        shared.await.map_err(|error| Self::clone_error(&error))
    }

    /// 条件に合う key の登録を外す。処理は止めず、外した後に来た要求は新しい処理を始める。
    /// 外された処理が終わっても、後から登録された同じ key の処理は残る。
    pub fn forget(&self, matches: impl Fn(&K) -> bool) {
        self.flights.lock().retain(|key, _| !matches(key));
    }

    /// `Error` は clone できないため、待機者ごとに kind と message を写した値を作る。
    fn clone_error(error: &Error) -> Error {
        let message = error.message().map(str::to_string).unwrap_or_else(|| error.kind().to_string());
        Error::new(error.kind().clone()).with_internal_message(message)
    }
}

#[cfg(test)]
mod tests {
    use std::{pin::pin, time::Duration};

    use futures::poll;
    use testresult::TestResult;
    use tokio::sync::oneshot;

    use super::*;

    /// Turns a wait that would never end into a failure of the test.
    const HANG: Duration = Duration::from_secs(30);

    fn flights() -> SingleFlight<u32, u32> {
        SingleFlight::new()
    }

    /// Work that ends with `value` once the returned sender is used.
    fn held(value: u32) -> (oneshot::Sender<()>, impl Future<Output = Result<u32>> + Send + 'static) {
        let (release, released) = oneshot::channel();
        let work = async move {
            released.await.ok();
            Ok(value)
        };
        (release, work)
    }

    async fn value(run: impl Future<Output = Result<Arc<u32>>>) -> TestResult<u32> {
        Ok(*tokio::time::timeout(HANG, run).await??)
    }

    #[tokio::test]
    async fn requests_at_once_share_one_run_and_a_later_one_starts_anew() -> TestResult {
        let flights = flights();
        let (release, work) = held(1);
        let mut first = pin!(flights.run(1, work));
        assert!(poll!(first.as_mut()).is_pending());
        let mut second = pin!(flights.run(1, async { Ok(2) }));
        assert!(poll!(second.as_mut()).is_pending());
        assert_eq!(value(flights.run(2, async { Ok(3) })).await?, 3, "another key has a run of its own");

        release.send(()).ok();
        assert_eq!((value(first).await?, value(second).await?), (1, 1));
        assert_eq!(value(flights.run(1, async { Ok(4) })).await?, 4, "a result is not kept");
        Ok(())
    }

    #[tokio::test]
    async fn a_forgotten_run_leaves_its_successor_registered_when_it_ends() -> TestResult {
        let flights = flights();
        let (release_first, work) = held(1);
        let mut first = pin!(flights.run(1, work));
        assert!(poll!(first.as_mut()).is_pending());
        flights.forget(|key| *key == 1);
        let (release_second, work) = held(2);
        let mut second = pin!(flights.run(1, work));
        assert!(poll!(second.as_mut()).is_pending());

        release_first.send(()).ok();
        assert_eq!(value(first).await?, 1);
        let mut third = pin!(flights.run(1, async { Ok(3) }));
        assert!(poll!(third.as_mut()).is_pending());
        release_second.send(()).ok();
        assert_eq!(
            (value(second).await?, value(third).await?),
            (2, 2),
            "a request joins the run that replaced the forgotten one"
        );
        Ok(())
    }

    #[tokio::test]
    async fn every_waiter_receives_the_kind_and_the_message_of_the_error() -> TestResult {
        let flights = flights();
        let failed = || flights.run(1, async { Err(Error::new(ErrorKind::InvalidFormat).with_internal_message("broken")) });
        let (first, second) = tokio::time::timeout(HANG, async { tokio::join!(failed(), failed()) }).await?;
        for error in [first.unwrap_err(), second.unwrap_err()] {
            assert_eq!((error.kind(), error.message()), (&ErrorKind::InvalidFormat, Some("broken")));
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_request_dropped_at_the_gate_starts_nothing() -> TestResult {
        let flights = flights();
        let (open, gate) = oneshot::channel::<()>();
        let (started, start) = oneshot::channel();
        {
            let pass = async { gate.await.map_err(|error| Error::from_error(error, ErrorKind::TaskError)) };
            let mut request = pin!(flights.run_gated(1, pass, |()| async move {
                started.send(()).ok();
                Ok(1)
            }));
            assert!(poll!(request.as_mut()).is_pending());
        }
        assert!(open.send(()).is_err(), "nobody waits at the gate");
        assert!(tokio::time::timeout(HANG, start).await?.is_err(), "the work is dropped without a start");
        Ok(())
    }

    #[tokio::test]
    async fn a_request_joins_a_run_that_started_while_it_waited_at_the_gate() -> TestResult {
        let flights = flights();
        let (open, gate) = oneshot::channel::<()>();
        let pass = async { gate.await.map_err(|error| Error::from_error(error, ErrorKind::TaskError)) };
        let mut waiting = pin!(flights.run_gated(1, pass, |()| async { Ok(8) }));
        assert!(poll!(waiting.as_mut()).is_pending());
        let (release, work) = held(7);
        let mut running = pin!(flights.run(1, work));
        assert!(poll!(running.as_mut()).is_pending());

        open.send(()).ok();
        assert!(poll!(waiting.as_mut()).is_pending());
        release.send(()).ok();
        assert_eq!((value(waiting).await?, value(running).await?), (7, 7));
        Ok(())
    }

    #[tokio::test]
    async fn a_run_whose_waiters_are_all_gone_ends_and_leaves_no_result() -> TestResult {
        let flights = flights();
        let (release, released) = oneshot::channel::<()>();
        let (ending, ended) = oneshot::channel();
        {
            let mut only = pin!(flights.run(1, async move {
                released.await.ok();
                ending.send(()).ok();
                Ok(1)
            }));
            assert!(poll!(only.as_mut()).is_pending());
        }
        release.send(()).ok();
        tokio::time::timeout(HANG, ended).await??;
        // The task that ran the work leaves the list right after it, so a request may still meet it once.
        tokio::time::timeout(HANG, async {
            while *flights.run(1, async { Ok(2) }).await? != 2 {
                tokio::task::yield_now().await;
            }
            Ok::<_, Error>(())
        })
        .await??;
        Ok(())
    }

    #[tokio::test]
    async fn a_run_that_panicked_fails_its_waiter_and_the_next_request_starts_anew() -> TestResult {
        let flights = flights();
        let failed = flights.run(1, async { panic!("the work is told to fail") });
        let error = tokio::time::timeout(HANG, failed).await?.unwrap_err();
        assert_eq!(*error.kind(), ErrorKind::TaskError);
        assert_eq!(value(flights.run(1, async { Ok(2) })).await?, 2);
        Ok(())
    }
}
