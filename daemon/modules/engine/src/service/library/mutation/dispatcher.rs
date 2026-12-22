use std::{
    collections::HashMap,
    future::Future,
    panic::AssertUnwindSafe,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use futures::FutureExt;
use parking_lot::RwLock;
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore, oneshot, watch},
    task::JoinHandle,
};

use crate::{prelude::*, service::library::mutation::LibraryChange};

/// Messages one observer's queue holds at most.
const QUEUE_CAPACITY: usize = 64;

/// Operations open at once. Each holds one completion slot in every queue for its whole life, so the limit stays below
/// `QUEUE_CAPACITY` to leave every queue slots that only commits can take.
const MAX_OPEN_OPERATIONS: usize = 32;

/// Identifies one operation across its changes and its completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OperationId(u64);

/// A consumer that keeps one service's state in step with Library changes.
///
/// Its worker processes one queue strictly in order, so it never sees a change before an earlier one.
pub trait LibraryChangeObserver: Send + 'static {
    /// What the observer keeps for one operation until its completion.
    type State: Default + Send;

    fn on_change(&mut self, state: &mut Self::State, change: &LibraryChange) -> impl Future<Output = ()> + Send;

    /// Runs after every change of the operation, including after a failure or a cancellation.
    fn on_complete(&mut self, state: Self::State) -> impl Future<Output = ()> + Send;
}

/// Work sent as a metadata command, which runs on the owning observer's worker and reports its result through a channel.
type Command = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

enum Message {
    Change { operation: OperationId, change: Arc<LibraryChange> },
    Complete { operation: OperationId, applied: Option<oneshot::Sender<()>> },
    Command(Command),
}

/// Owns one ordered queue and one worker per observer, and reports when an operation has been applied by all of them.
pub struct LibraryChangeDispatcher {
    /// In the fixed order in which every commit reserves its slots. Each queue keeps the name that addresses it.
    queues: RwLock<Vec<(&'static str, mpsc::Sender<Message>)>>,
    operations: Arc<Semaphore>,
    next_operation: AtomicU64,
    health: Arc<Health>,
    /// Becomes `true` when a worker fails, so that an operation waiting to be applied stops waiting.
    failure: watch::Sender<bool>,
    supervisors: Mutex<Vec<JoinHandle<()>>>,
}

#[derive(Default)]
struct Health {
    closing: AtomicBool,
    failed: AtomicBool,
    /// Set once the observers are complete, by the engine or by the first commit, after which none can be added.
    frozen: AtomicBool,
}

impl LibraryChangeDispatcher {
    pub fn new() -> Self {
        Self {
            queues: RwLock::new(Vec::new()),
            operations: Arc::new(Semaphore::new(MAX_OPEN_OPERATIONS)),
            next_operation: AtomicU64::new(0),
            health: Arc::default(),
            failure: watch::channel(false).0,
            supervisors: Mutex::new(Vec::new()),
        }
    }

    /// Starts the worker of `observer` and appends its queue to the fixed order.
    ///
    /// The observers are registered while the engine is assembled. A name that is taken, or a registration after the observers were
    /// frozen, is refused, so that no caller can change the fixed order under writes that have reserved their slots.
    pub(crate) fn observe<O: LibraryChangeObserver>(self: &Arc<Self>, name: &'static str, observer: O) -> Result<()> {
        if self.health.frozen.load(Ordering::SeqCst) {
            return Err(Error::new(ErrorKind::UnexpectedError).with_message(format!("library observers are frozen: {name}")));
        }
        if self.queues.read().iter().any(|(taken, _)| *taken == name) {
            return Err(Error::new(ErrorKind::UnexpectedError).with_message(format!("library observer is already registered: {name}")));
        }
        let (sender, receiver) = mpsc::channel(QUEUE_CAPACITY);
        let worker = tokio::spawn(Self::run(observer, receiver));
        let dispatcher = Arc::downgrade(self);
        let supervisor = tokio::spawn(async move {
            let result = worker.await;
            let Some(dispatcher) = dispatcher.upgrade() else {
                return;
            };
            // A worker also ends when its queue closes, at shutdown or after another worker failed.
            if result.is_ok() && (dispatcher.health.closing.load(Ordering::SeqCst) || dispatcher.health.failed.load(Ordering::SeqCst)) {
                return;
            }
            error!(observer = name, ?result, "library change observer stopped; writes are refused until restart");
            dispatcher.fail();
        });
        self.queues.write().push((name, sender));
        self.supervisors.lock().push(supervisor);
        Ok(())
    }

    /// Ends the registration of observers.
    pub(crate) fn freeze(&self) {
        self.health.frozen.store(true, Ordering::SeqCst);
    }

    async fn run<O: LibraryChangeObserver>(mut observer: O, mut receiver: mpsc::Receiver<Message>) {
        let mut states = HashMap::<OperationId, O::State>::new();
        while let Some(message) = receiver.recv().await {
            match message {
                Message::Change { operation, change } => {
                    let state = states.entry(operation).or_default();
                    observer.on_change(state, &change).await;
                }
                Message::Complete { operation, applied } => {
                    observer.on_complete(states.remove(&operation).unwrap_or_default()).await;
                    if let Some(applied) = applied {
                        _ = applied.send(());
                    }
                }
                Message::Command(command) => command.await,
            }
        }
    }

    /// Opens an operation. It waits while `MAX_OPEN_OPERATIONS` are open and reserves the completion slot of every queue.
    /// A worker failure ends the wait with an error.
    pub(crate) async fn open(&self) -> Result<OperationHandle> {
        self.check()?;
        self.until_failed(async {
            let permit = self
                .operations
                .clone()
                .acquire_owned()
                .await
                .map_err(|error| Error::from_error(error, ErrorKind::TaskError))?;
            let slots = self.reserve_all().await?;
            let id = OperationId(self.next_operation.fetch_add(1, Ordering::Relaxed));
            Ok(OperationHandle(Arc::new(OperationInner {
                id,
                completion: Mutex::new(slots),
                applied: Mutex::new(Vec::new()),
                failure: self.failure.subscribe(),
                _permit: permit,
            })))
        })
        .await
    }

    /// Reserves one slot in every queue for the next commit. Waiting can be cancelled, which releases what was reserved.
    /// A worker failure ends the wait with an error.
    pub(crate) async fn reserve(&self) -> Result<ChangeSlots> {
        self.check()?;
        self.until_failed(async { Ok(ChangeSlots(self.reserve_all().await?)) }).await
    }

    /// Sends a metadata command to the queue of `observer` and returns its result.
    ///
    /// The command runs after every message already queued for that observer, in the worker of its queue, and does not take the commit lock.
    /// Its own error returns to the caller. Waiting for room in the queue, and waiting for the command to finish, end when a worker fails.
    /// A shutdown that starts while the command waits for room refuses it; a command already queued is drained before shutdown returns.
    pub(crate) async fn command<T, Fut>(&self, observer: &'static str, work: Fut) -> Result<T>
    where
        T: Send + 'static,
        Fut: Future<Output = Result<T>> + Send + 'static,
    {
        self.check()?;
        let queue = self.queue(observer)?;
        let (sender, receiver) = oneshot::channel();
        let command: Command = Box::pin(async move {
            // A command that panics fails its own request. It must not stop the worker, which every later write of the observer depends on.
            let result = match AssertUnwindSafe(work).catch_unwind().await {
                Ok(result) => result,
                Err(_) => {
                    error!(observer, "a metadata command panicked");
                    Err(Error::new(ErrorKind::UnexpectedError).with_message("the metadata command panicked"))
                }
            };
            let _ = sender.send(result);
        });
        self.until_failed(async move {
            let permit = queue.reserve_owned().await.map_err(|_| Self::stopped())?;
            self.check()?;
            permit.send(Message::Command(command));
            Ok(())
        })
        .await?;
        let mut failure = self.failure.subscribe();
        tokio::select! {
            biased;
            result = receiver => match result {
                Ok(result) => result,
                Err(_) => Err(Self::stopped()),
            },
            _ = failure.wait_for(|failed| *failed) => Err(Self::stopped()),
        }
    }

    fn queue(&self, observer: &'static str) -> Result<mpsc::Sender<Message>> {
        self.queues
            .read()
            .iter()
            .find(|(name, _)| *name == observer)
            .map(|(_, queue)| queue.clone())
            .ok_or_else(|| Error::new(ErrorKind::UnexpectedError).with_message(format!("library observer is not registered: {observer}")))
    }

    /// Runs `work` unless a worker fails first. Dropping `work` releases what it had reserved.
    async fn until_failed<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        let mut failure = self.failure.subscribe();
        tokio::select! {
            biased;
            result = work => result,
            _ = failure.wait_for(|failed| *failed) => Err(Self::stopped()),
        }
    }

    async fn reserve_all(&self) -> Result<Vec<mpsc::OwnedPermit<Message>>> {
        self.freeze();
        let queues = self.queues.read().clone();
        let mut slots = Vec::with_capacity(queues.len());
        for (_, queue) in queues {
            slots.push(queue.reserve_owned().await.map_err(|_| Self::stopped())?);
        }
        self.check()?;
        Ok(slots)
    }

    /// Stops accepting operations, waits for the open ones to complete, lets the workers drain their queues, and joins them within `deadline`.
    pub(crate) async fn shutdown(&self, deadline: Duration) -> Result<()> {
        self.health.closing.store(true, Ordering::SeqCst);
        tokio::time::timeout(deadline, async {
            _ = self.operations.acquire_many(MAX_OPEN_OPERATIONS as u32).await;
            self.queues.write().clear();
            let supervisors = std::mem::take(&mut *self.supervisors.lock());
            for supervisor in supervisors {
                _ = supervisor.await;
            }
        })
        .await
        .map_err(|error| Error::from_error(error, ErrorKind::Timeout).with_message("library changes were not all applied before shutdown"))
    }

    /// A failed worker loses its queue, so no later change can be applied in order. Messages already queued are dropped with its receiver,
    /// but one sent into the closed queue afterwards, such as the completion of an operation that is still running, stays until the last
    /// sender is gone. The failure signal wakes whoever waits on such a message, and whoever waits for room in another queue.
    fn fail(&self) {
        self.health.failed.store(true, Ordering::SeqCst);
        self.queues.write().clear();
        self.failure.send_replace(true);
    }

    fn check(&self) -> Result<()> {
        if self.health.failed.load(Ordering::SeqCst) {
            return Err(Self::stopped());
        }
        if self.health.closing.load(Ordering::SeqCst) {
            return Err(Error::new(ErrorKind::Cancelled).with_message("the daemon is shutting down"));
        }
        Ok(())
    }

    fn stopped() -> Error {
        Error::new(ErrorKind::TaskError).with_message("library changes can no longer be applied; restart the daemon")
    }
}

impl Default for LibraryChangeDispatcher {
    fn default() -> Self {
        Self::new()
    }
}

/// One reserved slot in every queue, used by exactly one commit.
pub struct ChangeSlots(Vec<mpsc::OwnedPermit<Message>>);

impl ChangeSlots {
    /// Queues `change` to every observer. This never waits, so it can run under the commit lock.
    pub fn send(self, operation: OperationId, change: LibraryChange) {
        let change = Arc::new(change);
        for slot in self.0 {
            slot.send(Message::Change {
                operation,
                change: change.clone(),
            });
        }
    }
}

/// An open operation, held by whoever opened it. It stays open while any [`SharedOperation`] taken from it lives, and its completion
/// is sent once they and this handle are gone.
pub struct OperationHandle(Arc<OperationInner>);

/// What a commit holds so that the operation it belongs to cannot complete before the commit ends.
#[derive(Clone)]
pub struct SharedOperation {
    operation: Arc<OperationInner>,
}

impl SharedOperation {
    pub fn id(&self) -> OperationId {
        self.operation.id
    }
}

struct OperationInner {
    id: OperationId,
    completion: Mutex<Vec<mpsc::OwnedPermit<Message>>>,
    applied: Mutex<Vec<oneshot::Sender<()>>>,
    failure: watch::Receiver<bool>,
    _permit: OwnedSemaphorePermit,
}

impl OperationHandle {
    /// A handle for a commit that outlives the caller's wait.
    pub fn share(&self) -> SharedOperation {
        SharedOperation { operation: self.0.clone() }
    }

    /// Completes the operation and waits until every observer has applied it.
    ///
    /// The wait ends after every [`SharedOperation`], held by a running commit, has been dropped. It fails as soon as any observer worker
    /// stops, because the operation can no longer be known to have been applied.
    pub async fn finish(self) -> Result<()> {
        let mut failure = self.0.failure.clone();
        let mut waits = Vec::new();
        {
            let mut applied = self.0.applied.lock();
            for _ in 0..self.0.completion.lock().len() {
                let (sender, receiver) = oneshot::channel();
                applied.push(sender);
                waits.push(receiver);
            }
        }
        drop(self);
        for wait in waits {
            tokio::select! {
                biased;
                applied = wait => if applied.is_err() {
                    return Err(LibraryChangeDispatcher::stopped());
                },
                _ = failure.wait_for(|failed| *failed) => return Err(LibraryChangeDispatcher::stopped()),
            }
        }
        Ok(())
    }
}

impl Drop for OperationInner {
    /// Sending into a reserved slot never waits, so completion is sent even from a synchronous drop.
    fn drop(&mut self) {
        let mut applied = std::mem::take(self.applied.get_mut()).into_iter();
        for slot in std::mem::take(self.completion.get_mut()) {
            slot.send(Message::Complete {
                operation: self.id,
                applied: applied.next(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, pin::pin, time::Duration};

    use futures::poll;
    use testresult::TestResult;
    use tokio::sync::{
        Semaphore,
        mpsc::{UnboundedReceiver, UnboundedSender},
    };

    use super::*;
    use crate::service::library::mutation::{ChangeEndpoint, LibraryView};

    /// Turns a wait that would never end into a failure of the test.
    const HANG: Duration = Duration::from_secs(30);

    /// Reports what its worker saw, in order, and can be told to stall or to panic.
    struct Probe {
        name: &'static str,
        events: UnboundedSender<String>,
        /// Each message the worker handles takes one permit, so no permits stall it.
        gate: Option<Arc<Semaphore>>,
        panic_on_change: bool,
    }

    impl Probe {
        fn new(name: &'static str, events: &UnboundedSender<String>) -> Self {
            Self {
                name,
                events: events.clone(),
                gate: None,
                panic_on_change: false,
            }
        }

        fn stalled(mut self, gate: &Arc<Semaphore>) -> Self {
            self.gate = Some(gate.clone());
            self
        }

        fn panicking(mut self) -> Self {
            self.panic_on_change = true;
            self
        }

        async fn pass(&self) {
            if let Some(gate) = &self.gate {
                gate.acquire().await.expect("the gate stays open").forget();
            }
        }
    }

    impl LibraryChangeObserver for Probe {
        type State = Vec<String>;

        async fn on_change(&mut self, state: &mut Self::State, change: &LibraryChange) {
            self.pass().await;
            let LibraryChange::FileCreated(at) = change else {
                unreachable!("the tests send only created files");
            };
            assert!(!(self.panic_on_change && at.requested().path == "/boom"), "the observer is told to fail");
            state.push(at.requested().path.clone());
            self.events.send(format!("{} change {}", self.name, at.requested().path)).ok();
        }

        async fn on_complete(&mut self, state: Self::State) {
            self.pass().await;
            self.events.send(format!("{} complete {}", self.name, state.join(","))).ok();
        }
    }

    /// A dispatcher whose observers all report into one channel.
    struct Harness {
        dispatcher: Arc<LibraryChangeDispatcher>,
        events: UnboundedSender<String>,
        received: UnboundedReceiver<String>,
    }

    impl Harness {
        fn new() -> Self {
            let (events, received) = mpsc::unbounded_channel();
            Self {
                dispatcher: Arc::new(LibraryChangeDispatcher::new()),
                events,
                received,
            }
        }

        /// Starts an observer named `name`, shaped by `configure`.
        fn observe(&self, name: &'static str, configure: impl FnOnce(Probe) -> Probe) {
            self.dispatcher
                .observe(name, configure(Probe::new(name, &self.events)))
                .expect("the observer is registered");
        }

        fn created(path: &str) -> LibraryChange {
            LibraryChange::FileCreated(ChangeEndpoint {
                path: PathBuf::from("/srv").join(path.trim_start_matches('/')),
                views: vec![LibraryView {
                    library: "test".to_string(),
                    path: path.to_string(),
                }],
            })
        }

        async fn event(&mut self) -> TestResult<String> {
            Ok(tokio::time::timeout(Duration::from_secs(10), self.received.recv()).await?.expect("the observers are alive"))
        }

        fn id(operation: &OperationHandle) -> OperationId {
            operation.share().id()
        }

        /// Commits one change the way a scope does: reserve, then send.
        async fn commit(&self, operation: OperationId, path: &str) -> Result<()> {
            let slots = tokio::time::timeout(HANG, self.dispatcher.reserve()).await.expect("the queues have room")?;
            slots.send(operation, Self::created(path));
            Ok(())
        }

        /// Fills the queues until the next `reserve` has to wait, and returns that waiting reservation.
        /// The first queue is drained between sends, so the wait is on the stalled queues after it.
        async fn fill_until_blocked(&self, operation: OperationId) -> TestResult<std::pin::Pin<Box<impl Future<Output = Result<ChangeSlots>> + '_>>> {
            for _ in 0..=QUEUE_CAPACITY {
                let mut reserve = Box::pin(self.dispatcher.reserve());
                match poll!(reserve.as_mut()) {
                    std::task::Poll::Ready(slots) => slots?.send(operation, Harness::created("/x")),
                    std::task::Poll::Pending => return Ok(reserve),
                }
                tokio::task::yield_now().await;
            }
            panic!("the queue is bounded, so a reservation must have had to wait");
        }

        fn open_gate(gate: &Arc<Semaphore>) {
            gate.add_permits(Semaphore::MAX_PERMITS / 2);
        }
    }

    #[tokio::test]
    async fn mutation_lifecycle_applies_changes_in_commit_order_and_completes_once() -> TestResult {
        let mut harness = Harness::new();
        harness.observe("first", |probe| probe);
        harness.observe("second", |probe| probe);

        let operation = harness.dispatcher.open().await?;
        harness.commit(Harness::id(&operation), "/a").await?;
        harness.commit(Harness::id(&operation), "/b").await?;
        tokio::time::timeout(HANG, operation.finish()).await??;

        let mut seen = Vec::new();
        for _ in 0..6 {
            seen.push(harness.event().await?);
        }
        for name in ["first", "second"] {
            let own = seen.iter().filter(|line| line.starts_with(name)).map(String::as_str).collect::<Vec<_>>();
            assert_eq!(
                own,
                [format!("{name} change /a"), format!("{name} change /b"), format!("{name} complete /a,/b")],
                "each observer sees the changes of the operation in commit order, then one completion"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn mutation_lifecycle_refuses_a_duplicate_name_and_a_registration_after_the_first_commit() -> TestResult {
        let harness = Harness::new();
        harness.observe("only", |probe| probe);
        let duplicate = harness.dispatcher.observe("only", Probe::new("only", &harness.events));
        assert!(duplicate.is_err(), "a name that is taken cannot be registered again");

        let operation = harness.dispatcher.open().await?;
        tokio::time::timeout(HANG, operation.finish()).await??;
        let late = harness.dispatcher.observe("late", Probe::new("late", &harness.events));
        assert!(late.is_err(), "the observers are frozen once an operation has opened");
        Ok(())
    }

    #[tokio::test]
    async fn mutation_order_a_command_runs_after_earlier_changes_and_returns_its_own_error() -> TestResult {
        let mut harness = Harness::new();
        harness.observe("only", |probe| probe);
        let operation = harness.dispatcher.open().await?;
        harness.commit(Harness::id(&operation), "/before").await?;

        let events = harness.events.clone();
        let command = harness.dispatcher.command("only", async move {
            events.send("command ran".to_string()).ok();
            Err::<(), _>(Error::new(ErrorKind::InvalidInput).with_message("the command refused the write"))
        });
        let error = tokio::time::timeout(Duration::from_secs(10), command)
            .await?
            .expect_err("the command's own error returns to its caller");
        assert_eq!(*error.kind(), ErrorKind::InvalidInput);
        tokio::time::timeout(HANG, operation.finish()).await??;

        assert_eq!(harness.event().await?, "only change /before");
        assert_eq!(harness.event().await?, "command ran");
        assert_eq!(
            harness.event().await?,
            "only complete /before",
            "the worker keeps handling later messages after a command returns an error"
        );
        Ok(())
    }

    #[tokio::test]
    async fn mutation_order_a_panicking_command_fails_its_caller_and_keeps_the_worker() -> TestResult {
        let mut harness = Harness::new();
        harness.observe("only", |probe| probe);

        let command = harness.dispatcher.command::<(), _>("only", async { panic!("the command is told to fail") });
        let error = tokio::time::timeout(HANG, command).await?.expect_err("the panic fails the command's caller");
        assert_eq!(*error.kind(), ErrorKind::UnexpectedError);

        let operation = harness.dispatcher.open().await?;
        harness.commit(Harness::id(&operation), "/after").await?;
        tokio::time::timeout(HANG, operation.finish()).await??;
        assert_eq!(harness.event().await?, "only change /after", "the worker handles what comes after the panic");
        tokio::time::timeout(HANG, harness.dispatcher.command("only", async { Ok::<_, Error>(()) })).await??;
        Ok(())
    }

    #[tokio::test]
    async fn mutation_order_shutdown_runs_an_accepted_command_and_refuses_a_new_one() -> TestResult {
        let harness = Harness::new();
        let gate = Arc::new(Semaphore::new(0));
        harness.observe("slow", |probe| probe.stalled(&gate));
        let operation = harness.dispatcher.open().await?;
        harness.commit(Harness::id(&operation), "/held").await?;

        let ran = Arc::new(AtomicBool::new(false));
        let flag = ran.clone();
        let mut accepted = Box::pin(harness.dispatcher.command("slow", async move {
            flag.store(true, Ordering::SeqCst);
            Ok::<_, Error>(())
        }));
        assert!(poll!(accepted.as_mut()).is_pending(), "the command waits behind the stalled change");
        drop(operation);

        let dispatcher = harness.dispatcher.clone();
        let mut shutdown = pin!(dispatcher.shutdown(Duration::from_secs(10)));
        assert!(poll!(shutdown.as_mut()).is_pending(), "the worker has not drained its queue");
        assert!(
            tokio::time::timeout(HANG, harness.dispatcher.command("slow", async { Ok::<_, Error>(()) })).await?.is_err(),
            "a command is refused once shutdown began"
        );

        Harness::open_gate(&gate);
        shutdown.await?;
        tokio::time::timeout(HANG, accepted).await??;
        assert!(ran.load(Ordering::SeqCst), "the accepted command has run");
        Ok(())
    }

    #[tokio::test]
    async fn mutation_lifecycle_completes_an_operation_whose_caller_is_dropped() -> TestResult {
        let mut harness = Harness::new();
        harness.observe("only", |probe| probe);

        let operation = harness.dispatcher.open().await?;
        harness.commit(Harness::id(&operation), "/kept").await?;
        // The caller goes away without waiting, as a dropped request does.
        drop(operation);

        assert_eq!(harness.event().await?, "only change /kept");
        assert_eq!(harness.event().await?, "only complete /kept");
        Ok(())
    }

    #[tokio::test]
    async fn mutation_lifecycle_completion_waits_for_commits_still_running() -> TestResult {
        let mut harness = Harness::new();
        harness.observe("only", |probe| probe);

        let operation = harness.dispatcher.open().await?;
        let id = Harness::id(&operation);
        let running = operation.share();
        let mut finished = pin!(operation.finish());
        assert!(poll!(finished.as_mut()).is_pending(), "a commit that has not ended keeps the operation open");

        harness.commit(id, "/late").await?;
        drop(running);
        tokio::time::timeout(HANG, finished).await??;

        assert_eq!(harness.event().await?, "only change /late");
        assert_eq!(harness.event().await?, "only complete /late");
        Ok(())
    }

    #[tokio::test]
    async fn mutation_lifecycle_a_full_queue_blocks_a_commit_before_the_lock_until_drained() -> TestResult {
        let harness = Harness::new();
        let gate = Arc::new(Semaphore::new(0));
        harness.observe("slow", |probe| probe.stalled(&gate));

        let operation = harness.dispatcher.open().await?;
        let mut sent = 0;
        let blocked = loop {
            let mut reserve = Box::pin(harness.dispatcher.reserve());
            match poll!(reserve.as_mut()) {
                std::task::Poll::Ready(slots) => {
                    slots?.send(Harness::id(&operation), Harness::created("/x"));
                    sent += 1;
                    assert!(sent <= QUEUE_CAPACITY + 1, "the queue is bounded");
                }
                std::task::Poll::Pending => break reserve,
            }
        };

        Harness::open_gate(&gate);
        let slots = tokio::time::timeout(Duration::from_secs(10), blocked).await??;
        slots.send(Harness::id(&operation), Harness::created("/y"));
        tokio::time::timeout(HANG, operation.finish()).await??;
        Ok(())
    }

    #[tokio::test]
    async fn mutation_lifecycle_open_operations_leave_every_queue_slots_for_commits() -> TestResult {
        let harness = Harness::new();
        let gate = Arc::new(Semaphore::new(0));
        harness.observe("slow", |probe| probe.stalled(&gate));
        harness.observe("slower", |probe| probe.stalled(&gate));

        let mut operations = Vec::new();
        let mut slots = Vec::new();
        for _ in 0..MAX_OPEN_OPERATIONS {
            // Each tokio resource spends a task's cooperative budget, and `poll!` would report a pending future once it is spent.
            tokio::task::yield_now().await;
            let operation = tokio::time::timeout(Duration::from_secs(10), harness.dispatcher.open()).await??;
            let mut reserve = pin!(harness.dispatcher.reserve());
            let commit = poll!(reserve.as_mut());
            let std::task::Poll::Ready(commit) = commit else {
                panic!("an open operation always finds a slot for its commit while the observer is stalled");
            };
            slots.push(commit?);
            operations.push(operation);
        }
        assert!(
            poll!(pin!(harness.dispatcher.open())).is_pending(),
            "one more operation waits for a place instead of taking the slots of commits"
        );

        Harness::open_gate(&gate);
        for (operation, slot) in operations.into_iter().zip(slots) {
            slot.send(Harness::id(&operation), Harness::created("/x"));
            tokio::time::timeout(HANG, operation.finish()).await??;
        }
        Ok(())
    }

    #[tokio::test]
    async fn mutation_lifecycle_a_failed_worker_wakes_waiters_and_rejects_writes() -> TestResult {
        let harness = Harness::new();
        harness.observe("steady", |probe| probe);
        harness.observe("broken", Probe::panicking);

        // Another operation stays open, so the queue of the broken worker stays alive and keeps the messages sent into it after the failure.
        let bystander = harness.dispatcher.open().await?;
        let operation = harness.dispatcher.open().await?;
        harness.commit(Harness::id(&operation), "/boom").await?;
        tokio::time::timeout(Duration::from_secs(10), async {
            while harness.dispatcher.reserve().await.is_ok() {
                tokio::task::yield_now().await;
            }
        })
        .await?;

        let failure = tokio::time::timeout(Duration::from_secs(10), operation.finish()).await?;
        assert!(
            failure.is_err(),
            "the waiter wakes with an error instead of waiting for work that cannot be known to have been applied"
        );
        assert!(harness.dispatcher.open().await.is_err(), "new operations are rejected");
        assert!(harness.dispatcher.reserve().await.is_err(), "new commits are rejected");
        assert!(
            tokio::time::timeout(HANG, harness.dispatcher.command("steady", async { Ok::<(), Error>(()) }))
                .await?
                .is_err(),
            "new commands are rejected"
        );
        drop(bystander);
        Ok(())
    }

    #[tokio::test]
    async fn mutation_lifecycle_a_failure_wakes_a_command_waiting_on_another_full_queue() -> TestResult {
        let harness = Harness::new();
        let gate = Arc::new(Semaphore::new(0));
        harness.observe("broken", Probe::panicking);
        harness.observe("slow", |probe| probe.stalled(&gate));

        let operation = harness.dispatcher.open().await?;
        let failing = harness.dispatcher.reserve().await?;
        let _blocked = harness.fill_until_blocked(Harness::id(&operation)).await?;
        let mut command = Box::pin(harness.dispatcher.command("slow", async { Ok::<(), Error>(()) }));
        assert!(poll!(command.as_mut()).is_pending(), "the command waits for room in the full queue");
        failing.send(Harness::id(&operation), Harness::created("/boom"));

        let result = tokio::time::timeout(Duration::from_secs(10), command).await?;
        assert!(result.is_err(), "a command waiting for room stops waiting once another worker has failed");
        Ok(())
    }

    #[tokio::test]
    async fn mutation_lifecycle_a_failure_wakes_a_commit_waiting_on_another_full_queue() -> TestResult {
        let harness = Harness::new();
        let gate = Arc::new(Semaphore::new(0));
        harness.observe("broken", Probe::panicking);
        harness.observe("slow", |probe| probe.stalled(&gate));

        let operation = harness.dispatcher.open().await?;
        // The change that makes the first worker fail needs a slot in the queue that is about to be full, so it is reserved first.
        let failing = harness.dispatcher.reserve().await?;
        let blocked = harness.fill_until_blocked(Harness::id(&operation)).await?;
        failing.send(Harness::id(&operation), Harness::created("/boom"));

        let result = tokio::time::timeout(Duration::from_secs(10), blocked).await?;
        assert!(
            result.is_err(),
            "a commit waiting for a healthy but stalled queue stops waiting once another worker has failed"
        );
        Ok(())
    }

    #[tokio::test]
    async fn mutation_lifecycle_a_failure_wakes_an_operation_waiting_for_a_place() -> TestResult {
        let harness = Harness::new();
        harness.observe("broken", Probe::panicking);

        let mut operations = Vec::new();
        for _ in 0..MAX_OPEN_OPERATIONS {
            operations.push(harness.dispatcher.open().await?);
        }
        let mut waiting = Box::pin(harness.dispatcher.open());
        assert!(poll!(waiting.as_mut()).is_pending(), "every place is taken");

        harness.commit(Harness::id(&operations[0]), "/boom").await?;
        let result = tokio::time::timeout(Duration::from_secs(10), waiting).await?;
        assert!(result.is_err(), "the operation waiting for a place stops waiting instead of waiting for another one to end");
        Ok(())
    }

    #[tokio::test]
    async fn mutation_lifecycle_cancelling_a_reservation_releases_the_slots_it_took() -> TestResult {
        let harness = Harness::new();
        let gate = Arc::new(Semaphore::new(0));
        harness.observe("free", |probe| probe);
        harness.observe("slow", |probe| probe.stalled(&gate));

        let operation = harness.dispatcher.open().await?;
        let blocked = harness.fill_until_blocked(Harness::id(&operation)).await?;
        let first = harness.dispatcher.queues.read()[0].1.clone();
        assert_eq!(
            first.max_capacity() - first.capacity(),
            2,
            "the queue holds the slot of the operation's completion and the slot the waiting reservation took before it waited"
        );

        drop(blocked);
        assert_eq!(first.max_capacity() - first.capacity(), 1, "cancelling the wait gives the partial reservation back");
        Harness::open_gate(&gate);
        tokio::time::timeout(HANG, operation.finish()).await??;
        Ok(())
    }

    #[tokio::test]
    async fn mutation_lifecycle_shutdown_waits_for_open_operations_and_then_refuses_new_ones() -> TestResult {
        let mut harness = Harness::new();
        harness.observe("only", |probe| probe);

        let operation = harness.dispatcher.open().await?;
        harness.commit(Harness::id(&operation), "/draining").await?;

        let dispatcher = harness.dispatcher.clone();
        let mut shutdown = pin!(dispatcher.shutdown(Duration::from_secs(10)));
        assert!(poll!(shutdown.as_mut()).is_pending(), "an open operation holds the shutdown");
        assert!(harness.dispatcher.open().await.is_err(), "no new operation starts once shutdown began");

        drop(operation);
        shutdown.await?;
        assert_eq!(harness.event().await?, "only change /draining");
        assert_eq!(harness.event().await?, "only complete /draining", "accepted work is applied before shutdown returns");
        Ok(())
    }

    #[tokio::test]
    async fn mutation_lifecycle_shutdown_reports_work_that_does_not_drain_in_time() -> TestResult {
        let harness = Harness::new();
        let gate = Arc::new(Semaphore::new(0));
        harness.observe("stuck", |probe| probe.stalled(&gate));

        let operation = harness.dispatcher.open().await?;
        harness.commit(Harness::id(&operation), "/pending").await?;
        drop(operation);

        let error = harness.dispatcher.shutdown(Duration::from_millis(50)).await.expect_err("the stalled worker cannot drain");
        assert_eq!(*error.kind(), ErrorKind::Timeout);
        Harness::open_gate(&gate);
        Ok(())
    }
}
