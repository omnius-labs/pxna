use std::path::{Component, Path, PathBuf};

use crate::{
    model::{Entry, EntryForm, EntryMetadata, EntrySummary, EntryType, FsEntryDetail, FsEntryKind, LinkTarget, NestedPathBuf},
    service::{MediaKind, NestedFsEntry, NestedFsEntrySummary},
};

use crate::prelude::*;

/// engine の entry を、Library 相対の連結 path を持つ API の entry へ写す。
pub struct EntryConverter<'a> {
    library_root: &'a Path,
}

impl<'a> EntryConverter<'a> {
    pub(crate) fn new(library_root: &'a Path) -> Self {
        Self { library_root }
    }

    pub fn convert(&self, entry: &NestedFsEntry) -> Result<Entry> {
        let segments = self.relative_segments(&entry.path)?;
        let path = format!("/{}", segments.join("/"));
        let name = segments.last().cloned().unwrap_or_default();

        let mut metadata = EntryMetadata::new(entry.meta.len, entry.meta.readonly);
        metadata.created_at = entry.meta.created;
        metadata.modified_at = entry.meta.modified;
        metadata.accessed_at = entry.meta.accessed;
        // 画像と動画は、サムネイルの生成の判定と同じ拡張子の表から MIME type を決める。クライアントは接頭辞でタイルの種類を決める。
        if matches!(entry.detail, FsEntryDetail::File { .. }) {
            metadata.content_type = MediaKind::content_type(&name).map(str::to_string);
        }

        let detail = match &entry.detail {
            FsEntryDetail::File { archive } => EntryForm::File { archive: *archive },
            FsEntryDetail::Dir { has_children } => EntryForm::Folder { has_children: *has_children },
            FsEntryDetail::Link { target, target_kind } => EntryForm::Link {
                target: self.link_target_of(&entry.path, target.as_deref(), *target_kind),
            },
        };
        Ok(Entry::new(path, name, metadata, detail))
    }

    pub fn convert_summary(&self, entry: &NestedFsEntrySummary) -> Result<EntrySummary> {
        let segments = self.relative_segments(&entry.path)?;
        let path = format!("/{}", segments.join("/"));
        let name = segments.last().cloned().unwrap_or_default();
        Ok(EntrySummary::new(path, name, Self::kind(entry.kind), entry.archive))
    }

    /// 最外の host path を Library 相対の segment に直し、archive の内側の segment を連結する。
    fn relative_segments(&self, path: &NestedPathBuf) -> Result<Vec<String>> {
        let mut iter = path.iter();
        let local = iter.next().unwrap_or_default();
        let relative = Path::new(local)
            .strip_prefix(self.library_root)
            .map_err(|_| Error::new(ErrorKind::UnexpectedError).with_message(format!("entry is outside of the library: {local}")))?;

        let mut segments = relative.iter().map(|segment| segment.to_string_lossy().into_owned()).collect::<Vec<_>>();
        for inner in iter {
            segments.extend(inner.split('/').filter(|segment| !segment.is_empty()).map(str::to_string));
        }
        Ok(segments)
    }

    /// Library の外を指す target や、archive 内の target は host の path を漏らさないよう `None` にする。
    /// target が存在しない壊れたリンクも、辿れない path を返さないよう `None` にする。
    fn link_target_of(&self, link_path: &NestedPathBuf, target: Option<&str>, target_kind: Option<FsEntryKind>) -> Option<LinkTarget> {
        let path = match (link_path.rank(), target, target_kind) {
            (0, Some(target), Some(_)) => self.link_target(link_path, target)?,
            _ => return None,
        };
        Some(LinkTarget {
            path,
            kind: Self::kind(target_kind?),
        })
    }

    fn link_target(&self, link_path: &NestedPathBuf, target: &str) -> Option<String> {
        let link_path = Path::new(link_path.iter().next()?);
        let joined = match Path::new(target).is_absolute() {
            true => PathBuf::from(target),
            false => link_path.parent()?.join(target),
        };

        let mut normalized = PathBuf::new();
        for component in joined.components() {
            match component {
                Component::ParentDir => {
                    normalized.pop();
                }
                Component::CurDir => {}
                other => normalized.push(other),
            }
        }

        let relative = normalized.strip_prefix(self.library_root).ok()?;
        let segments = relative.iter().map(|segment| segment.to_str()).collect::<Option<Vec<_>>>()?;
        Some(format!("/{}", segments.join("/")))
    }

    fn kind(kind: FsEntryKind) -> EntryType {
        match kind {
            FsEntryKind::File => EntryType::File,
            FsEntryKind::Dir => EntryType::Folder,
            FsEntryKind::Link => EntryType::Link,
        }
    }
}

#[cfg(test)]
mod tests {
    use testresult::TestResult;

    use super::*;

    fn nested(segments: &[&str]) -> TestResult<NestedPathBuf> {
        let mut path = NestedPathBuf::new();
        for segment in segments {
            path.push_str(segment)?;
        }
        Ok(path)
    }

    #[test]
    fn joins_archive_segments_to_library_relative_path_test() -> TestResult {
        let root = std::env::current_dir()?.join("library");
        let converter = EntryConverter::new(&root);

        let local = root.join("photos").join("a.7z");
        let path = nested(&[local.to_str().ok_or("non-utf8")?, "dir/x.png"])?;
        assert_eq!(converter.relative_segments(&path)?, ["photos", "a.7z", "dir", "x.png"]);

        let outside = std::env::current_dir()?.join("outside");
        let path = nested(&[outside.to_str().ok_or("non-utf8")?])?;
        assert_eq!(*converter.relative_segments(&path).unwrap_err().kind(), ErrorKind::UnexpectedError);
        Ok(())
    }

    #[test]
    fn hides_link_target_outside_of_library_test() -> TestResult {
        let root = std::env::current_dir()?.join("library");
        let converter = EntryConverter::new(&root);
        let link = root.join("photos").join("link");
        let link_path = nested(&[link.to_str().ok_or("non-utf8")?])?;
        let target = |path: &str, kind: EntryType| Some(LinkTarget { path: path.to_string(), kind });

        let inside = converter.link_target_of(&link_path, Some("../docs/a.txt"), Some(FsEntryKind::File));
        assert_eq!(inside, target("/docs/a.txt", EntryType::File));

        let escaped = converter.link_target_of(&link_path, Some("../../outside/a.txt"), Some(FsEntryKind::File));
        assert_eq!(escaped, None);

        let outside = std::env::current_dir()?.join("outside");
        let absolute = converter.link_target_of(&link_path, outside.to_str(), Some(FsEntryKind::Dir));
        assert_eq!(absolute, None);

        let archived = nested(&[root.join("a.7z").to_str().ok_or("non-utf8")?, "link"])?;
        let in_archive = converter.link_target_of(&archived, Some("x.png"), Some(FsEntryKind::File));
        assert_eq!(in_archive, None);

        let broken = converter.link_target_of(&link_path, Some("../docs/missing.txt"), None);
        assert_eq!(broken, None);
        Ok(())
    }
}
