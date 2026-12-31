use std::{fs::File, io, path::Path};

/// Forces what was written to reach the disk, so that a power failure cannot undo it.
///
/// Some filesystems, such as network mounts, have no such operation. They count as synced, because the caller can do nothing more there.
pub struct DiskSync;

impl DiskSync {
    /// Syncs the content and the metadata of an open file.
    pub fn file(file: &File) -> io::Result<()> {
        match file.sync_all() {
            Err(e) if sys::is_unsupported(&e) => sys::sync_without_device_flush(file),
            result => result,
        }
    }

    /// Syncs the names in `dir`, which a rename into it changes. Only Unix can do this.
    #[cfg(unix)]
    pub fn dir(dir: &Path) -> io::Result<()> {
        Self::file(&File::open(dir)?)
    }

    #[cfg(not(unix))]
    pub fn dir(_dir: &Path) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(unix)]
mod sys {
    use std::{fs::File, io};

    use rustix::io::Errno;

    // omnius-lint:allow(free-fn) keep the per-OS error codes at the boundary of the cfg module
    pub fn is_unsupported(e: &io::Error) -> bool {
        [Errno::INVAL, Errno::NOSYS, Errno::NOTSUP, Errno::OPNOTSUPP, Errno::NOTTY]
            .iter()
            .any(|errno| e.raw_os_error() == Some(errno.raw_os_error()))
    }

    /// macOS syncs with a request to the device that some filesystems refuse although they have a plain `fsync`.
    // omnius-lint:allow(free-fn) keep the system call at the boundary of the cfg module
    pub fn sync_without_device_flush(file: &File) -> io::Result<()> {
        match rustix::fs::fsync(file).map_err(io::Error::from) {
            Err(e) if is_unsupported(&e) => Ok(()),
            result => result,
        }
    }
}

#[cfg(not(unix))]
mod sys {
    use std::{fs::File, io};

    // omnius-lint:allow(free-fn) keep the per-OS error codes at the boundary of the cfg module
    pub fn is_unsupported(e: &io::Error) -> bool {
        e.kind() == io::ErrorKind::Unsupported
    }

    // omnius-lint:allow(free-fn) match the function of the Unix module, where a second way to sync exists
    pub fn sync_without_device_flush(_file: &File) -> io::Result<()> {
        Ok(())
    }
}
