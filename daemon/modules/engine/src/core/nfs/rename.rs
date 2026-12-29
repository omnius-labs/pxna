use std::path::{Path, PathBuf};

use crate::prelude::*;

/// 候補名の上限。これを超えたら `LimitExceeded` とする。
const MAX_RENAME_CANDIDATES: u32 = 10_000;

/// What to do when the destination of a rename or a publication already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictPolicy {
    Fail,
    Skip,
    Overwrite,
    Rename,
}

/// What a rename or a publication under a [`ConflictPolicy`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Publish {
    /// `replaced` tells whether an existing entry at `dst` was replaced. Only `Overwrite` can replace one.
    Published {
        dst: String,
        replaced: bool,
    },
    Skipped,
}

/// A rename within one filesystem that follows a [`ConflictPolicy`] where the destination is taken.
///
/// Publishing a staging file and renaming an entry of the user both go through it.
pub struct ConflictRename;

impl ConflictRename {
    pub async fn apply(src: PathBuf, dst: PathBuf, conflict: ConflictPolicy) -> Result<Publish> {
        tokio::task::spawn_blocking(move || Self::apply_blocking(&src, &dst, conflict)).await?
    }

    fn apply_blocking(src: &Path, dst: &Path, conflict: ConflictPolicy) -> Result<Publish> {
        match conflict {
            ConflictPolicy::Fail => match rename_no_replace(src, dst)? {
                RenameOutcome::Renamed => Self::created(dst),
                RenameOutcome::AlreadyExists => Err(Error::new(ErrorKind::AlreadyExists).with_internal_message(format!("destination already exists: {}", dst.display()))),
            },
            ConflictPolicy::Skip => match rename_no_replace(src, dst)? {
                RenameOutcome::Renamed => Self::created(dst),
                RenameOutcome::AlreadyExists => Ok(Publish::Skipped),
            },
            ConflictPolicy::Overwrite => {
                // Inspect the final entry without following a link. The answer is exact only while no other writer
                // touches `dst` before the rename, which the caller must guarantee for its own writes.
                let replaced = match std::fs::symlink_metadata(dst) {
                    Ok(_) => true,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                    Err(e) => return Err(e.into()),
                };
                // 既存 destination を先に削除せず、OS の atomic replace に任せる。
                std::fs::rename(src, dst)?;
                Ok(Publish::Published {
                    dst: Self::to_string(dst)?,
                    replaced,
                })
            }
            ConflictPolicy::Rename => Self::rename_to_free_name(src, dst),
        }
    }

    fn rename_to_free_name(src: &Path, dst: &Path) -> Result<Publish> {
        if rename_no_replace(src, dst)? == RenameOutcome::Renamed {
            return Self::created(dst);
        }

        let dir = dst
            .parent()
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_internal_message(format!("destination has no parent: {}", dst.display())))?;
        let name = dst
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_internal_message(format!("destination has no file name: {}", dst.display())))?;

        for n in 1..=MAX_RENAME_CANDIDATES {
            let candidate = dir.join(Self::candidate_name(name, n));
            if rename_no_replace(src, &candidate)? == RenameOutcome::Renamed {
                return Self::created(&candidate);
            }
        }

        Err(Error::new(ErrorKind::LimitExceeded).with_internal_message(format!("exhausted {MAX_RENAME_CANDIDATES} rename candidates for {}", dst.display())))
    }

    /// A publication that took a vacant name.
    fn created(dst: &Path) -> Result<Publish> {
        Ok(Publish::Published {
            dst: Self::to_string(dst)?,
            replaced: false,
        })
    }

    /// `photo.jpg` から `photo (1).jpg` を作る。
    fn candidate_name(name: &str, n: u32) -> String {
        match name.rfind('.').filter(|&i| i > 0) {
            Some(i) => format!("{} ({}){}", &name[..i], n, &name[i..]),
            None => format!("{name} ({n})"),
        }
    }

    fn to_string(path: &Path) -> Result<String> {
        path.to_str()
            .map(str::to_string)
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_internal_message(format!("path is not valid UTF-8: {}", path.display())))
    }
}

/// 既存 destination を置換しない rename の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RenameOutcome {
    Renamed,
    AlreadyExists,
}

/// destination が既に存在する場合に、それを置換せず `AlreadyExists` を返す rename。
///
/// `Fail`、`Skip`、`Rename` の 3 つの conflict policy は、いずれも「存在しないことを確認してから
/// 公開する」という不可分な操作を必要とする。存在確認と rename を別々に行うと、その間に
/// destination が作られた場合に既存 file を黙って上書きする。
///
/// OS の primitive を使えない環境（古い kernel、no-replace rename に非対応の filesystem）では、
/// 存在確認 + rename へ退避する。この経路でだけ競合の窓が残る。
// omnius-lint:allow(free-fn) rename操作をconflict policyとcfg moduleの間のOS境界として置く
fn rename_no_replace(src: &Path, dst: &Path) -> Result<RenameOutcome> {
    match sys::rename_no_replace(src, dst) {
        Some(r) => r,
        None => rename_no_replace_fallback(src, dst),
    }
}

/// rename が別 filesystem をまたいだために失敗したかどうか。
///
/// 判定できたときだけ copy 経由の move へ退避する。
// omnius-lint:allow(free-fn) OS error codeの判定をrename境界へ閉じる
pub fn is_cross_device(e: &Error) -> bool {
    let Some(source) = std::error::Error::source(e) else {
        return false;
    };
    let Some(io) = source.downcast_ref::<std::io::Error>() else {
        return false;
    };
    io.raw_os_error() == Some(sys::CROSS_DEVICE_ERROR)
}

// omnius-lint:allow(free-fn) OS API非対応時のrename fallbackをplatform境界で共有する
fn rename_no_replace_fallback(src: &Path, dst: &Path) -> Result<RenameOutcome> {
    match std::fs::symlink_metadata(dst) {
        Ok(_) => return Ok(RenameOutcome::AlreadyExists),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    std::fs::rename(src, dst)?;
    Ok(RenameOutcome::Renamed)
}

#[cfg(unix)]
mod sys {
    use std::path::Path;

    use rustix::{
        fs::{CWD, RenameFlags, renameat_with},
        io::Errno,
    };

    use crate::prelude::*;

    use super::RenameOutcome;

    pub const CROSS_DEVICE_ERROR: i32 = Errno::XDEV.raw_os_error();

    /// `None` は「この環境では OS の primitive を使えない」を意味し、呼び出し側が退避する。
    // omnius-lint:allow(free-fn) Unixのrename system callをcfg moduleのOS境界として公開する
    pub fn rename_no_replace(src: &Path, dst: &Path) -> Option<Result<RenameOutcome>> {
        match renameat_with(CWD, src, CWD, dst, RenameFlags::NOREPLACE) {
            Ok(()) => Some(Ok(RenameOutcome::Renamed)),
            Err(Errno::EXIST) => Some(Ok(RenameOutcome::AlreadyExists)),
            // 古い kernel、no-replace rename に非対応の filesystem、古い macOS。
            Err(Errno::NOSYS) | Err(Errno::INVAL) | Err(Errno::NOTSUP) => None,
            Err(e) => Some(Err(Error::from_error(std::io::Error::from(e), ErrorKind::IoError).with_internal_message("rename failed"))),
        }
    }
}

#[cfg(windows)]
mod sys {
    use std::{os::windows::ffi::OsStrExt as _, path::Path};

    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_NOT_SAME_DEVICE},
        Storage::FileSystem::MoveFileExW,
    };

    use crate::prelude::*;

    use super::RenameOutcome;

    pub const CROSS_DEVICE_ERROR: i32 = ERROR_NOT_SAME_DEVICE as i32;

    // omnius-lint:allow(free-fn) Windows FFIの文字列変換をcfg moduleのOS境界へ閉じる
    fn to_wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    /// `MoveFileExW` は `MOVEFILE_REPLACE_EXISTING` を渡さなければ既存 destination を置換しない。
    // omnius-lint:allow(free-fn) Windowsのrename APIをcfg moduleのOS境界として公開する
    pub fn rename_no_replace(src: &Path, dst: &Path) -> Option<Result<RenameOutcome>> {
        let src = to_wide(src);
        let dst = to_wide(dst);

        // SAFETY: どちらも NUL 終端された有効な UTF-16 の buffer である。
        let ok = unsafe { MoveFileExW(src.as_ptr(), dst.as_ptr(), 0) };
        if ok != 0 {
            return Some(Ok(RenameOutcome::Renamed));
        }

        let e = std::io::Error::last_os_error();
        match e.raw_os_error().map(|n| n as u32) {
            Some(ERROR_ALREADY_EXISTS) | Some(ERROR_FILE_EXISTS) => Some(Ok(RenameOutcome::AlreadyExists)),
            _ => Some(Err(Error::from_error(e, ErrorKind::IoError).with_internal_message("rename failed"))),
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod sys {
    use std::path::Path;

    use crate::prelude::*;

    use super::RenameOutcome;

    pub const CROSS_DEVICE_ERROR: i32 = -1;

    // omnius-lint:allow(free-fn) 未対応OSのrename fallback契約をcfg moduleの境界として公開する
    pub fn rename_no_replace(_src: &Path, _dst: &Path) -> Option<Result<RenameOutcome>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use testresult::TestResult;

    use super::*;

    /// The name and the content of every file in `dir`, in name order.
    fn files(dir: &Path) -> TestResult<Vec<(String, Vec<u8>)>> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            files.push((entry.file_name().to_string_lossy().into_owned(), std::fs::read(entry.path())?));
        }
        files.sort();
        Ok(files)
    }

    fn file(name: &str, content: &[u8]) -> (String, Vec<u8>) {
        (name.to_string(), content.to_vec())
    }

    fn published(dst: &Path, replaced: bool) -> Publish {
        Publish::Published {
            dst: dst.to_str().unwrap().to_string(),
            replaced,
        }
    }

    /// Renames a new file `src` with the content `new` in `dir` to `dst`.
    async fn rename(dir: &Path, dst: &Path, policy: ConflictPolicy) -> Result<Publish> {
        let src = dir.join("src");
        std::fs::write(&src, b"new")?;
        ConflictRename::apply(src, dst.to_path_buf(), policy).await
    }

    /// Data loss: the content that is renamed must arrive whatever the policy is.
    #[tokio::test]
    async fn a_rename_to_a_free_name_takes_it() -> TestResult {
        for policy in [ConflictPolicy::Fail, ConflictPolicy::Skip, ConflictPolicy::Overwrite, ConflictPolicy::Rename] {
            let dir = tempfile::tempdir()?;
            let dst = dir.path().join("photo.jpg");

            assert_eq!(rename(dir.path(), &dst, policy).await?, published(&dst, false), "{policy:?}");
            assert_eq!(files(dir.path())?, [file("photo.jpg", b"new")], "{policy:?}");
        }
        Ok(())
    }

    /// Data loss: only `Overwrite` may change the file that is there, and a source that was not renamed stays.
    #[tokio::test]
    async fn a_rename_onto_an_existing_file_follows_the_conflict_policy() -> TestResult {
        for (policy, expected, left) in [
            (ConflictPolicy::Fail, Err(ErrorKind::AlreadyExists), vec![file("photo.jpg", b"old"), file("src", b"new")]),
            (ConflictPolicy::Skip, Ok(None), vec![file("photo.jpg", b"old"), file("src", b"new")]),
            (ConflictPolicy::Overwrite, Ok(Some(("photo.jpg", true))), vec![file("photo.jpg", b"new")]),
            (
                ConflictPolicy::Rename,
                Ok(Some(("photo (1).jpg", false))),
                vec![file("photo (1).jpg", b"new"), file("photo.jpg", b"old")],
            ),
        ] {
            let dir = tempfile::tempdir()?;
            let expected = expected.map(|taken: Option<(&str, bool)>| taken.map_or(Publish::Skipped, |(name, replaced)| published(&dir.path().join(name), replaced)));
            let dst = dir.path().join("photo.jpg");
            std::fs::write(&dst, b"old")?;

            let outcome = rename(dir.path(), &dst, policy).await.map_err(|error| error.kind().clone());
            assert_eq!(outcome, expected, "{policy:?}");
            assert_eq!(files(dir.path())?, left, "{policy:?}");
        }
        Ok(())
    }

    /// Data loss: a number that is taken belongs to another file.
    #[tokio::test]
    async fn a_rename_past_a_taken_number_takes_the_next_one() -> TestResult {
        let dir = tempfile::tempdir()?;
        let dst = dir.path().join("photo.jpg");
        std::fs::write(&dst, b"a")?;
        std::fs::write(dir.path().join("photo (1).jpg"), b"b")?;

        assert_eq!(rename(dir.path(), &dst, ConflictPolicy::Rename).await?, published(&dir.path().join("photo (2).jpg"), false));
        assert_eq!(files(dir.path())?, [file("photo (1).jpg", b"b"), file("photo (2).jpg", b"new"), file("photo.jpg", b"a")]);
        Ok(())
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_overwrite_replaces_a_link_itself_and_not_its_target() -> TestResult {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("target.jpg");
        let dst = dir.path().join("photo.jpg");
        std::fs::write(&target, b"target")?;
        std::os::unix::fs::symlink(&target, &dst)?;

        assert_eq!(rename(dir.path(), &dst, ConflictPolicy::Overwrite).await?, published(&dst, true));
        assert!(!std::fs::symlink_metadata(&dst)?.is_symlink(), "the link entry itself is replaced");
        assert_eq!(std::fs::read(&dst)?, b"new");
        assert_eq!(std::fs::read(&target)?, b"target", "the link target is untouched");
        Ok(())
    }

    /// Data loss: neither the primitive of the OS nor the fallback may replace a file.
    #[test]
    fn an_existing_destination_is_reported_and_left_alone() -> TestResult {
        let renames: [(&str, fn(&Path, &Path) -> Result<RenameOutcome>); 2] = [("primitive", rename_no_replace), ("fallback", rename_no_replace_fallback)];
        for (name, rename) in renames {
            let dir = tempfile::tempdir()?;
            let src = dir.path().join("src");
            let dst = dir.path().join("dst");
            std::fs::write(&src, b"a")?;
            std::fs::write(&dst, b"b")?;

            assert_eq!(rename(&src, &dst)?, RenameOutcome::AlreadyExists, "{name}");
            assert_eq!(std::fs::read(&dst)?, b"b", "{name}");
            assert_eq!(std::fs::read(&src)?, b"a", "{name}");
        }
        Ok(())
    }
}
