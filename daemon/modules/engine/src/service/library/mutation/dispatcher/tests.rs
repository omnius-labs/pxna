use std::{path::PathBuf, pin::pin, time::Duration};

use futures::poll;
use testresult::TestResult;
use tokio::sync::{
    Semaphore,
    mpsc::{UnboundedReceiver, UnboundedSender},
};

use super::*;
use crate::service::library::mutation::{ChangeEndpoint, LibraryView};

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

    /// Commits one change the way a scope does: reserve, then send.
    async fn commit(&self, operation: OperationId, path: &str) -> Result<()> {
        self.dispatcher.reserve().await?.send(operation, Self::created(path));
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
async fn mutation_lifecycle_applies_changes_in_commit_order_and_completes_once_test() -> TestResult {
    let mut harness = Harness::new();
    harness.observe("first", |probe| probe);
    harness.observe("second", |probe| probe);

    let operation = harness.dispatcher.open().await?;
    harness.commit(operation.id(), "/a").await?;
    harness.commit(operation.id(), "/b").await?;
    operation.finish().await?;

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
async fn mutation_lifecycle_refuses_a_duplicate_name_and_a_registration_after_the_first_commit_test() -> TestResult {
    let harness = Harness::new();
    harness.observe("only", |probe| probe);
    let duplicate = harness.dispatcher.observe("only", Probe::new("only", &harness.events));
    assert!(duplicate.is_err(), "a name that is taken cannot be registered again");
    assert_eq!(harness.dispatcher.observers(), ["only"]);

    let operation = harness.dispatcher.open().await?;
    operation.finish().await?;
    let late = harness.dispatcher.observe("late", Probe::new("late", &harness.events));
    assert!(late.is_err(), "the observers are frozen once an operation has opened");
    assert_eq!(harness.dispatcher.observers(), ["only"]);
    Ok(())
}

#[tokio::test]
async fn mutation_order_a_command_runs_after_earlier_changes_and_returns_its_own_error_test() -> TestResult {
    let mut harness = Harness::new();
    harness.observe("only", |probe| probe);
    let operation = harness.dispatcher.open().await?;
    harness.commit(operation.id(), "/before").await?;

    let events = harness.events.clone();
    let command = harness.dispatcher.command("only", async move {
        events.send("command ran".to_string()).ok();
        Err::<(), _>(Error::new(ErrorKind::InvalidInput).with_message("the command refused the write"))
    });
    let error = tokio::time::timeout(Duration::from_secs(10), command)
        .await?
        .expect_err("the command's own error returns to its caller");
    assert_eq!(*error.kind(), ErrorKind::InvalidInput);
    operation.finish().await?;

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
async fn mutation_order_a_panicking_command_fails_its_caller_and_keeps_the_worker_test() -> TestResult {
    let mut harness = Harness::new();
    harness.observe("only", |probe| probe);

    let error = harness
        .dispatcher
        .command::<(), _>("only", async { panic!("the command is told to fail") })
        .await
        .expect_err("the panic fails the command's caller");
    assert_eq!(*error.kind(), ErrorKind::UnexpectedError);

    let operation = harness.dispatcher.open().await?;
    harness.commit(operation.id(), "/after").await?;
    operation.finish().await?;
    assert_eq!(harness.event().await?, "only change /after", "the worker handles what comes after the panic");
    harness.dispatcher.command("only", async { Ok::<_, Error>(()) }).await?;
    Ok(())
}

#[tokio::test]
async fn mutation_order_shutdown_runs_an_accepted_command_and_refuses_a_new_one_test() -> TestResult {
    let harness = Harness::new();
    let gate = Arc::new(Semaphore::new(0));
    harness.observe("slow", |probe| probe.stalled(&gate));
    let operation = harness.dispatcher.open().await?;
    harness.commit(operation.id(), "/held").await?;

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
        harness.dispatcher.command("slow", async { Ok::<_, Error>(()) }).await.is_err(),
        "a command is refused once shutdown began"
    );

    Harness::open_gate(&gate);
    shutdown.await?;
    accepted.await?;
    assert!(ran.load(Ordering::SeqCst), "the accepted command has run");
    Ok(())
}

#[tokio::test]
async fn mutation_lifecycle_completes_an_operation_whose_caller_is_dropped_test() -> TestResult {
    let mut harness = Harness::new();
    harness.observe("only", |probe| probe);

    let operation = harness.dispatcher.open().await?;
    harness.commit(operation.id(), "/kept").await?;
    // The caller goes away without waiting, as a dropped request does.
    drop(operation);

    assert_eq!(harness.event().await?, "only change /kept");
    assert_eq!(harness.event().await?, "only complete /kept");
    Ok(())
}

#[tokio::test]
async fn mutation_lifecycle_completion_waits_for_commits_still_running_test() -> TestResult {
    let mut harness = Harness::new();
    harness.observe("only", |probe| probe);

    let operation = harness.dispatcher.open().await?;
    let id = operation.id();
    let running = operation.share();
    let mut finished = pin!(operation.finish());
    assert!(poll!(finished.as_mut()).is_pending(), "a commit that has not ended keeps the operation open");

    harness.commit(id, "/late").await?;
    drop(running);
    finished.await?;

    assert_eq!(harness.event().await?, "only change /late");
    assert_eq!(harness.event().await?, "only complete /late");
    Ok(())
}

#[tokio::test]
async fn mutation_lifecycle_a_full_queue_blocks_a_commit_before_the_lock_until_drained_test() -> TestResult {
    let harness = Harness::new();
    let gate = Arc::new(Semaphore::new(0));
    harness.observe("slow", |probe| probe.stalled(&gate));

    let operation = harness.dispatcher.open().await?;
    let mut sent = 0;
    let blocked = loop {
        let mut reserve = Box::pin(harness.dispatcher.reserve());
        match poll!(reserve.as_mut()) {
            std::task::Poll::Ready(slots) => {
                slots?.send(operation.id(), Harness::created("/x"));
                sent += 1;
                assert!(sent <= QUEUE_CAPACITY + 1, "the queue is bounded");
            }
            std::task::Poll::Pending => break reserve,
        }
    };

    Harness::open_gate(&gate);
    let slots = tokio::time::timeout(Duration::from_secs(10), blocked).await??;
    slots.send(operation.id(), Harness::created("/y"));
    operation.finish().await?;
    Ok(())
}

#[tokio::test]
async fn mutation_lifecycle_open_operations_leave_every_queue_slots_for_commits_test() -> TestResult {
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
        slot.send(operation.id(), Harness::created("/x"));
        operation.finish().await?;
    }
    Ok(())
}

#[tokio::test]
async fn mutation_lifecycle_a_failed_worker_wakes_waiters_and_rejects_writes_test() -> TestResult {
    let harness = Harness::new();
    harness.observe("steady", |probe| probe);
    harness.observe("broken", Probe::panicking);

    // Another operation stays open, so the queue of the broken worker stays alive and keeps the messages sent into it after the failure.
    let bystander = harness.dispatcher.open().await?;
    let operation = harness.dispatcher.open().await?;
    harness.commit(operation.id(), "/boom").await?;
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
        harness.dispatcher.command("steady", async { Ok::<(), Error>(()) }).await.is_err(),
        "new commands are rejected"
    );
    drop(bystander);
    Ok(())
}

#[tokio::test]
async fn mutation_lifecycle_a_failure_wakes_a_command_waiting_on_another_full_queue_test() -> TestResult {
    let harness = Harness::new();
    let gate = Arc::new(Semaphore::new(0));
    harness.observe("broken", Probe::panicking);
    harness.observe("slow", |probe| probe.stalled(&gate));

    let operation = harness.dispatcher.open().await?;
    let failing = harness.dispatcher.reserve().await?;
    let _blocked = harness.fill_until_blocked(operation.id()).await?;
    let mut command = Box::pin(harness.dispatcher.command("slow", async { Ok::<(), Error>(()) }));
    assert!(poll!(command.as_mut()).is_pending(), "the command waits for room in the full queue");
    failing.send(operation.id(), Harness::created("/boom"));

    let result = tokio::time::timeout(Duration::from_secs(10), command).await?;
    assert!(result.is_err(), "a command waiting for room stops waiting once another worker has failed");
    Ok(())
}

#[tokio::test]
async fn mutation_lifecycle_a_failure_wakes_a_commit_waiting_on_another_full_queue_test() -> TestResult {
    let harness = Harness::new();
    let gate = Arc::new(Semaphore::new(0));
    harness.observe("broken", Probe::panicking);
    harness.observe("slow", |probe| probe.stalled(&gate));

    let operation = harness.dispatcher.open().await?;
    // The change that makes the first worker fail needs a slot in the queue that is about to be full, so it is reserved first.
    let failing = harness.dispatcher.reserve().await?;
    let blocked = harness.fill_until_blocked(operation.id()).await?;
    failing.send(operation.id(), Harness::created("/boom"));

    let result = tokio::time::timeout(Duration::from_secs(10), blocked).await?;
    assert!(
        result.is_err(),
        "a commit waiting for a healthy but stalled queue stops waiting once another worker has failed"
    );
    Ok(())
}

#[tokio::test]
async fn mutation_lifecycle_a_failure_wakes_an_operation_waiting_for_a_place_test() -> TestResult {
    let harness = Harness::new();
    harness.observe("broken", Probe::panicking);

    let mut operations = Vec::new();
    for _ in 0..MAX_OPEN_OPERATIONS {
        operations.push(harness.dispatcher.open().await?);
    }
    let mut waiting = Box::pin(harness.dispatcher.open());
    assert!(poll!(waiting.as_mut()).is_pending(), "every place is taken");

    harness.commit(operations[0].id(), "/boom").await?;
    let result = tokio::time::timeout(Duration::from_secs(10), waiting).await?;
    assert!(result.is_err(), "the operation waiting for a place stops waiting instead of waiting for another one to end");
    Ok(())
}

#[tokio::test]
async fn mutation_lifecycle_cancelling_a_reservation_releases_the_slots_it_took_test() -> TestResult {
    let harness = Harness::new();
    let gate = Arc::new(Semaphore::new(0));
    harness.observe("free", |probe| probe);
    harness.observe("slow", |probe| probe.stalled(&gate));

    let operation = harness.dispatcher.open().await?;
    let blocked = harness.fill_until_blocked(operation.id()).await?;
    let first = harness.dispatcher.queues.read()[0].1.clone();
    assert_eq!(
        first.max_capacity() - first.capacity(),
        2,
        "the queue holds the slot of the operation's completion and the slot the waiting reservation took before it waited"
    );

    drop(blocked);
    assert_eq!(first.max_capacity() - first.capacity(), 1, "cancelling the wait gives the partial reservation back");
    Harness::open_gate(&gate);
    operation.finish().await?;
    Ok(())
}

#[tokio::test]
async fn mutation_lifecycle_shutdown_waits_for_open_operations_and_then_refuses_new_ones_test() -> TestResult {
    let mut harness = Harness::new();
    harness.observe("only", |probe| probe);

    let operation = harness.dispatcher.open().await?;
    harness.commit(operation.id(), "/draining").await?;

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
async fn mutation_lifecycle_shutdown_reports_work_that_does_not_drain_in_time_test() -> TestResult {
    let harness = Harness::new();
    let gate = Arc::new(Semaphore::new(0));
    harness.observe("stuck", |probe| probe.stalled(&gate));

    let operation = harness.dispatcher.open().await?;
    harness.commit(operation.id(), "/pending").await?;
    drop(operation);

    let error = harness.dispatcher.shutdown(Duration::from_millis(50)).await.expect_err("the stalled worker cannot drain");
    assert_eq!(*error.kind(), ErrorKind::Timeout);
    Harness::open_gate(&gate);
    Ok(())
}
