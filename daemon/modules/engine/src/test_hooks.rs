//! Points in the production code where a test can hold the work, built only with the `test-hooks` feature.
//!
//! A held point is process-wide. `cargo nextest` runs every test in a process of its own, so a test that holds a point
//! does not hold the work of another test.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

use tokio::sync::{Notify, watch};

use crate::prelude::*;

/// A named point in the production code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TestPoint {
    /// Right after the rename that publishes a file returns, whether it published the file, skipped it, or failed,
    /// and before the caller sees the result.
    Published,
    /// Right after the removal of a file or a folder returns, whether it removed the entry or failed, and before the
    /// caller sees the result.
    Removed,
}

struct Gate {
    reached: Notify,
    released: watch::Sender<bool>,
}

static HELD: LazyLock<Mutex<HashMap<TestPoint, Arc<Gate>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// A point that the test holds. The work that reaches it waits until the test releases it or drops this value.
pub struct HeldPoint {
    point: TestPoint,
    gate: Arc<Gate>,
}

impl HeldPoint {
    pub fn hold(point: TestPoint) -> Self {
        let gate = Arc::new(Gate {
            reached: Notify::new(),
            released: watch::channel(false).0,
        });
        HELD.lock().insert(point, gate.clone());
        Self { point, gate }
    }

    /// Waits until the work reaches the point.
    pub async fn reached(&self) {
        self.gate.reached.notified().await;
    }

    /// Lets every work that waits at the point go on, and stops holding it.
    pub fn release(self) {}

    /// Called at the point: waits while a test holds it.
    pub(crate) async fn pass(point: TestPoint) {
        let Some(gate) = HELD.lock().get(&point).cloned() else {
            return;
        };
        let mut released = gate.released.subscribe();
        gate.reached.notify_one();
        let _ = released.wait_for(|released| *released).await;
    }
}

impl Drop for HeldPoint {
    fn drop(&mut self) {
        let mut held = HELD.lock();
        if held.get(&self.point).is_some_and(|gate| Arc::ptr_eq(gate, &self.gate)) {
            held.remove(&self.point);
        }
        self.gate.released.send_replace(true);
    }
}
