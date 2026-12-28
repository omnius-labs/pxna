use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::prelude::*;

/// An image file that an external program writes, in a temporary directory that is removed when this is dropped.
pub(super) struct OutputImage {
    path: PathBuf,
    _dir: TempDir,
}

impl OutputImage {
    /// The program may choose the format by the extension of `file_name`. The file does not exist until the program writes it.
    pub(super) fn new(file_name: &str) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        Ok(Self {
            path: dir.path().join(file_name),
            _dir: dir,
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the written image. If it is missing or empty, `source`, the file it was made from, cannot be read, which is an `UnsupportedType`.
    pub(super) async fn read(&self, source: &Path) -> Result<Vec<u8>> {
        let bytes = match tokio::fs::read(&self.path).await {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        if bytes.is_empty() {
            return Err(Error::new(ErrorKind::UnsupportedType).with_internal_message(format!("no image can be read: {}", source.display())));
        }
        Ok(bytes)
    }
}
