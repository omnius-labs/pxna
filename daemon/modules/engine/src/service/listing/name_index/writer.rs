use std::sync::Arc;

use tokio::sync::{mpsc, oneshot};

use crate::prelude::*;

use super::{
    NameKind,
    health::Health,
    repo::{ArchiveContents, FolderChildren, NameRepo},
};

/// How many queued changes wait for the writer. Aggregation waits when the queue is full, so memory stays bounded.
const QUEUE: usize = 64;
/// How many queued changes the writer takes in one pass. The folders among them share one transaction.
const BATCH_OPS: usize = 256;

/// A change to the index. The paths are clean (`EntryPath::clean`).
pub enum Change {
    Children(FolderChildren),
    Entry { library: String, path: String, kind: NameKind, generation: i64 },
    Keep { library: String, folder: String, generation: i64 },
    Sweep { library: String, scope: String, generation: i64 },
    Remove { library: String, path: String },
    Rename { library: String, src: String, dst: String },
    Archive(ArchiveContents),
    ArchiveIdentity { library: String, path: String, identity: String },
    ForgetArchive { library: String, path: String },
    Usable { library: String, generation: i64 },
    Begin { library: String, generation: i64 },
}

struct QueuedChange {
    change: Change,
    /// Told when the change has been applied, for a caller that waits for it.
    done: Option<oneshot::Sender<()>>,
}

/// The queue of the changes to the index, which one task applies in the order they were queued.
pub struct NameWriter {
    sender: mpsc::Sender<QueuedChange>,
    health: Arc<Health>,
}

impl NameWriter {
    /// Starts the task, which ends when the writer is dropped.
    pub fn start(repo: NameRepo, health: Arc<Health>) -> Self {
        let (sender, receiver) = mpsc::channel(QUEUE);
        tokio::spawn(Self::run(repo, health.clone(), receiver));
        Self { sender, health }
    }

    /// Queues a change and returns without waiting for it to be applied.
    pub async fn queue(&self, change: Change) {
        if !self.health.is_disabled() {
            let _ = self.sender.send(QueuedChange { change, done: None }).await;
        }
    }

    /// Queues a change and waits until it has been applied.
    pub async fn apply(&self, change: Change) {
        if self.health.is_disabled() {
            return;
        }
        let (done, finished) = oneshot::channel();
        if self.sender.send(QueuedChange { change, done: Some(done) }).await.is_ok() {
            let _ = finished.await;
        }
    }

    async fn run(repo: NameRepo, health: Arc<Health>, mut receiver: mpsc::Receiver<QueuedChange>) {
        while let Some(first) = receiver.recv().await {
            let mut batch = vec![first];
            while batch.len() < BATCH_OPS
                && let Ok(next) = receiver.try_recv()
            {
                batch.push(next);
            }
            Self::apply_batch(&repo, &health, batch).await;
        }
    }

    /// Applies the changes in order. The folders that follow each other share one transaction, which is finished before any other change and at
    /// the end, so that the folders are visible as soon as the queue is idle.
    async fn apply_batch(repo: &NameRepo, health: &Health, batch: Vec<QueuedChange>) {
        let mut folders = Vec::new();
        for queued in batch {
            match queued {
                QueuedChange {
                    change: Change::Children(children),
                    done: None,
                } => folders.push(children),
                QueuedChange { change, done } => {
                    Self::apply_folders(repo, health, std::mem::take(&mut folders)).await;
                    if !health.is_disabled() {
                        health.settle(Self::apply_change(repo, change).await);
                    }
                    if let Some(done) = done {
                        let _ = done.send(());
                    }
                }
            }
        }
        Self::apply_folders(repo, health, folders).await;
    }

    async fn apply_folders(repo: &NameRepo, health: &Health, folders: Vec<FolderChildren>) {
        if !folders.is_empty() && !health.is_disabled() {
            health.settle(repo.write_children(&folders).await);
        }
    }

    async fn apply_change(repo: &NameRepo, change: Change) -> Result<()> {
        match change {
            Change::Children(children) => repo.write_children(&[children]).await,
            Change::Entry { library, path, kind, generation } => repo.upsert(&library, &path, kind, generation).await,
            Change::Keep { library, folder, generation } => repo.stamp(&library, &folder, generation).await,
            Change::Sweep { library, scope, generation } => repo.sweep(&library, &scope, generation).await,
            Change::Remove { library, path } => repo.remove(&library, &path).await,
            Change::Rename { library, src, dst } => repo.rename(&library, &src, &dst).await,
            Change::Archive(contents) => repo.replace_archive(contents).await,
            Change::ArchiveIdentity { library, path, identity } => repo.set_archive_identity(&library, &path, &identity).await,
            Change::ForgetArchive { library, path } => repo.forget_archive(&library, &path).await,
            Change::Usable { library, generation } => repo.mark_usable(&library, generation).await,
            Change::Begin { library, generation } => repo.begin_scan(&library, generation).await,
        }
    }
}
