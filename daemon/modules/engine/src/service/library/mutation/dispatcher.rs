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

    /// The observers in the fixed order in which commits reserve their slots.
    // omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
    #[cfg(test)]
    pub fn observers(&self) -> Vec<&'static str> {
        self.queues.read().iter().map(|(name, _)| *name).collect()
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
    // omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
    #[cfg(test)]
    pub fn id(&self) -> OperationId {
        self.0.id
    }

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

/// A worker held by [`LibraryChangeDispatcher::hold`].
// omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
#[cfg(test)]
pub struct QueueHold {
    gate: Arc<Semaphore>,
    task: JoinHandle<Result<()>>,
}

// omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
#[cfg(test)]
impl QueueHold {
    /// Lets the worker go on and waits until it has.
    pub async fn release(self) -> Result<()> {
        self.gate.add_permits(1);
        self.task.await.map_err(|error| Error::from_error(error, ErrorKind::TaskError))?
    }
}

// omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
#[cfg(test)]
impl LibraryChangeDispatcher {
    /// Keeps the worker of `observer` busy until the hold is released, so that what is sent to its queue afterwards waits behind it.
    /// It is the only way outside the engine to stop a worker, and it runs no work of the caller's.
    pub async fn hold(self: &Arc<Self>, observer: &'static str) -> Result<QueueHold> {
        let gate = Arc::new(Semaphore::new(0));
        let (started, running) = oneshot::channel();
        let task = {
            let (dispatcher, gate) = (self.clone(), gate.clone());
            tokio::spawn(async move {
                dispatcher
                    .command(observer, async move {
                        started.send(()).ok();
                        gate.acquire().await.expect("the gate stays open").forget();
                        Ok(())
                    })
                    .await
            })
        };
        running.await.map_err(|error| Error::from_error(error, ErrorKind::TaskError))?;
        Ok(QueueHold { gate, task })
    }

    /// The slots of `observer`'s queue that are taken, by queued messages and by reservations that have not sent yet.
    pub fn taken_slots(&self, observer: &'static str) -> usize {
        let queue = self.queue(observer).expect("the observer is registered");
        queue.max_capacity() - queue.capacity()
    }
}

#[cfg(test)]
mod tests;
