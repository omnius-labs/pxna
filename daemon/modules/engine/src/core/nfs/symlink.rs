/// What reading an entry does when its path names a symlink.
///
/// Only the last segment is meant, as a link in an earlier segment is always followed.
/// A link inside an archive is never followed, so both values return the link itself there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymlinkPolicy {
    /// Reads the target. A link that is broken is `NotFound`.
    Follow,
    /// Reads the link itself, as a listing returns it.
    NoFollow,
}
