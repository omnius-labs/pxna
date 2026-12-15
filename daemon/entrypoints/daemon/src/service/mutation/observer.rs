//! The observers that keep each service in step with Library changes (Library Mutation Design §4.2).

mod listing;
mod rating_tag;
mod shelf;
mod thumbnail;
mod timeline;

pub use listing::ListingObserver;
pub use rating_tag::RatingTagObserver;
pub use shelf::ShelfObserver;
pub use thumbnail::ThumbnailObserver;
pub use timeline::TimelineObserver;

/// The queue name of the RatingTag observer, to which rating and tag commands are sent.
pub const RATING_TAG_OBSERVER: &str = "rating_tag";
/// The queue name of the Shelf observer, to which Shelf and folder setting commands are sent.
pub const SHELF_OBSERVER: &str = "shelf";

use crate::prelude::*;

/// How an observer applies a metadata write that failed.
struct MetadataRetry;

impl MetadataRetry {
    const ATTEMPTS: usize = 3;

    /// Repeats a write that gives the same result however often it runs, so that a failure whose outcome is unknown, such as a commit
    /// that reported an error after it took effect, does no harm.
    async fn idempotent<F, Fut>(what: &'static str, view: &str, mut write: F)
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = omnius_pxna_engine::Result<()>>,
    {
        for attempt in 1..=Self::ATTEMPTS {
            match write().await {
                Ok(()) => return,
                Err(error) if attempt == Self::ATTEMPTS => warn!(what, view, ?error, "library change: cannot update metadata"),
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(50 * attempt as u64)).await,
            }
        }
    }

    /// Runs a write once. A move clears its destination before it carries the rows, so repeating it after a commit that took effect
    /// would clear the rows it had carried.
    async fn once<Fut>(what: &'static str, view: &str, write: Fut)
    where
        Fut: std::future::Future<Output = omnius_pxna_engine::Result<()>>,
    {
        if let Err(error) = write.await {
            warn!(what, view, ?error, "library change: cannot update metadata");
        }
    }
}

#[cfg(test)]
mod tests;
