use std::{future::Future, sync::Arc};

use crate::{
    prelude::*,
    service::library::mutation::{ChangeEndpoint, LibraryChange, LibraryMutation, scope::Shared},
};

/// What a commit did: the value its caller gets, and the change to record when the tree changed.
pub(super) struct Effect<T> {
    pub value: T,
    pub change: Option<LibraryChange>,
}

impl<T> Effect<T> {
    pub fn changed(value: T, change: LibraryChange) -> Self {
        Self { value, change: Some(change) }
    }

    pub fn unchanged(value: T) -> Self {
        Self { value, change: None }
    }
}

impl LibraryMutation {
    /// Runs one single-entry effect and records what it did.
    ///
    /// The slot in every observer queue is reserved first, so a slow observer delays the commit without anyone waiting for room under the lock.
    /// The effect then runs in a task of its own, under the commit lock, and sends its change before it releases the lock.
    /// If the caller is dropped meanwhile, the task still finishes and the operation stays open until it has.
    pub(super) async fn commit<T, F, Fut>(&self, effect: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Shared>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Effect<T>>> + Send + 'static,
    {
        self.check_cancelled()?;
        // Waiting for room in the queues is preparation too, so a cancellation ends it and gives back what it had reserved.
        let slots = self.prepare(self.shared.dispatcher.reserve()).await?;
        let shared = self.shared.clone();
        let operation = self.operation.clone();
        let cancel = self.cancel.clone();
        let task = tokio::spawn(async move {
            let _open = &operation;
            let _lock = shared.commit_lock.lock().await;
            // omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
            #[cfg(test)]
            {
                let gate = shared.gate.lock().take();
                if let Some(gate) = gate {
                    gate.reached.notify_one();
                    gate.release.acquire().await.expect("the gate stays open").forget();
                }
            }
            // A cancellation that came while the commit waited for the lock still stops it, because nothing has changed yet.
            if cancel.is_cancelled() {
                return Err(Error::new(ErrorKind::Cancelled));
            }
            let Effect { value, change } = effect(shared.clone()).await?;
            if let Some(change) = change {
                slots.send(operation.id(), change);
            }
            Ok(value)
        });
        task.await
            .map_err(|error| Error::from_error(error, ErrorKind::TaskError).with_message("a commit stopped before it finished"))?
    }

    /// Runs the preparation of a commit, which a cancellation can stop.
    pub(super) async fn prepare<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        tokio::select! {
            biased;
            result = work => result,
            _ = self.cancel.cancelled() => Err(Error::new(ErrorKind::Cancelled)),
        }
    }

    /// Where a physical path appears, for the change that records an effect at it.
    pub(super) fn endpoint(&self, library: &str, path: &std::path::Path) -> Result<ChangeEndpoint> {
        self.shared.roots.endpoint(library, path)
    }
}
