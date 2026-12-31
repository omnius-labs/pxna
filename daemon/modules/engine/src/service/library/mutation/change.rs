use std::path::{Path, PathBuf};

use crate::{prelude::*, service::library::LibraryConfig};

/// What one commit did to the tree, as described in Library Mutation Design §3.1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LibraryChange {
    /// A file was published at a vacant name, including a renamed name after a conflict.
    FileCreated(ChangeEndpoint),
    /// An existing file or link was replaced by a published file.
    FileModified(ChangeEndpoint),
    /// A file or link was removed.
    FileDeleted(ChangeEndpoint),
    FolderCreated(ChangeEndpoint),
    FolderDeleted(ChangeEndpoint),
    /// An entry was renamed or one file was moved. A folder rename covers its subtree.
    Moved {
        from: ChangeEndpoint,
        to: ChangeEndpoint,
        folder: bool,
        /// Whether the move replaced a file at the destination.
        replaced: bool,
    },
    /// A source folder was removed after its children were moved one by one. The children have their own changes.
    FolderMoved {
        from: ChangeEndpoint,
        to: ChangeEndpoint,
        /// Whether the destination folder existed before the move.
        merged: bool,
    },
}

/// One side of a change: the physical path and every Library that sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChangeEndpoint {
    pub path: PathBuf,
    /// The view the caller named comes first.
    pub views: Vec<LibraryView>,
}

impl ChangeEndpoint {
    /// The Library and path the caller named.
    pub fn requested(&self) -> &LibraryView {
        &self.views[0]
    }

    /// The path this endpoint has as an Entry of `library`, if that Library sees it and the change does not cover its root.
    pub fn entry_view(&self, library: &str) -> Option<&LibraryView> {
        self.views.iter().find(|view| view.library == library && !view.covers_root())
    }

    /// How a move from this endpoint to `to` applies to rows that each Library keeps separately.
    ///
    /// The requested pair carries its rows even across Libraries. Every other Library that sees both endpoints carries its own rows
    /// within itself, and one that sees only the source forgets them. Each view is used once, and a view that sees only the destination needs nothing.
    pub fn moves_to<'a>(&'a self, to: &'a ChangeEndpoint) -> Vec<ViewMove<'a>> {
        let mut moves = vec![ViewMove::Carry {
            from: self.requested(),
            to: to.requested(),
        }];
        for from in &self.views[1..] {
            let to = to.views[1..].iter().find(|to| to.library == from.library && !to.covers_root());
            match to {
                Some(to) if !from.covers_root() => moves.push(ViewMove::Carry { from, to }),
                _ => moves.push(ViewMove::Forget(from)),
            }
        }
        moves
    }
}

/// What a move means for one Library's rows.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ViewMove<'a> {
    Carry { from: &'a LibraryView, to: &'a LibraryView },
    Forget(&'a LibraryView),
}

/// Where a physical path appears in one Library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LibraryView {
    pub library: String,
    /// The Library-relative path. It is `/` when the changed path contains the Library's root, so the whole Library is affected.
    pub path: String,
}

impl LibraryView {
    /// Whether the change covers the Library's root rather than one Entry in it.
    pub fn covers_root(&self) -> bool {
        self.path == "/"
    }
}

/// The configured Library roots, used to find every Library that sees a physical path.
#[derive(Clone, Debug)]
pub(crate) struct LibraryRoots {
    roots: Vec<(String, PathBuf)>,
}

impl LibraryRoots {
    pub fn new(libraries: &[LibraryConfig]) -> Self {
        Self {
            roots: libraries.iter().map(|library| (library.id.clone(), library.path.clone())).collect(),
        }
    }

    /// The endpoint of `path`, named through `requested`. Matching compares path components without resolving links,
    /// so a sibling that only shares a text prefix is not matched.
    pub fn endpoint(&self, requested: &str, path: &Path) -> Result<ChangeEndpoint> {
        let mut views = Vec::new();
        for (library, root) in &self.roots {
            let relative = match path.strip_prefix(root) {
                // A root at or under the changed path is covered as a whole.
                Ok(relative) if relative.as_os_str().is_empty() => "/".to_string(),
                Ok(relative) => Self::relative(relative)?,
                Err(_) if root.starts_with(path) => "/".to_string(),
                Err(_) => continue,
            };
            let view = LibraryView {
                library: library.clone(),
                path: relative,
            };
            if *library == requested && !view.covers_root() {
                views.insert(0, view);
            } else {
                views.push(view);
            }
        }
        if views.first().is_none_or(|view| view.library != requested || view.covers_root()) {
            return Err(Error::new(ErrorKind::InvalidInput).with_public_message("the path is not inside the requested library"));
        }
        Ok(ChangeEndpoint { path: path.to_path_buf(), views })
    }

    fn relative(relative: &Path) -> Result<String> {
        let mut segments = Vec::new();
        for component in relative.components() {
            let segment = component
                .as_os_str()
                .to_str()
                .ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_public_message("path is not UTF-8"))?;
            segments.push(segment);
        }
        Ok(format!("/{}", segments.join("/")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots() -> LibraryRoots {
        LibraryRoots {
            roots: vec![
                ("data".to_string(), PathBuf::from("/srv/data")),
                ("same".to_string(), PathBuf::from("/srv/data")),
                ("sub".to_string(), PathBuf::from("/srv/data/sub")),
                ("sibling".to_string(), PathBuf::from("/srv/data/sub2")),
                ("deep".to_string(), PathBuf::from("/srv/data/album/deep")),
            ],
        }
    }

    #[test]
    fn library_views_cover_equal_nested_and_covered_roots() -> Result<()> {
        let endpoint = roots().endpoint("sub", Path::new("/srv/data/sub/x.jpg"))?;
        let views = endpoint.views.iter().map(|view| (view.library.as_str(), view.path.as_str())).collect::<Vec<_>>();
        assert_eq!(views, [("sub", "/x.jpg"), ("data", "/sub/x.jpg"), ("same", "/sub/x.jpg")]);

        let endpoint = roots().endpoint("data", Path::new("/srv/data/sub"))?;
        let views = endpoint.views.iter().map(|view| (view.library.as_str(), view.path.as_str())).collect::<Vec<_>>();
        assert_eq!(views, [("data", "/sub"), ("same", "/sub"), ("sub", "/")], "a prefix sibling is not matched");

        let endpoint = roots().endpoint("data", Path::new("/srv/data/album"))?;
        let views = endpoint.views.iter().map(|view| (view.library.as_str(), view.path.as_str())).collect::<Vec<_>>();
        assert_eq!(views, [("data", "/album"), ("same", "/album"), ("deep", "/")], "a root below the changed path is covered");
        Ok(())
    }

    #[test]
    fn view_moves_use_each_endpoint_once() -> Result<()> {
        let roots = roots();
        // Moving `sub/a.jpg` to `b.jpg` through `sub` -> `data`: `sub` loses the source, `same` sees both ends.
        let from = roots.endpoint("sub", Path::new("/srv/data/sub/a.jpg"))?;
        let to = roots.endpoint("data", Path::new("/srv/data/b.jpg"))?;
        let moves = from
            .moves_to(&to)
            .into_iter()
            .map(|movement| match movement {
                ViewMove::Carry { from, to } => format!("{}:{}->{}:{}", from.library, from.path, to.library, to.path),
                ViewMove::Forget(view) => format!("forget {}:{}", view.library, view.path),
            })
            .collect::<Vec<_>>();
        assert_eq!(moves, ["sub:/a.jpg->data:/b.jpg", "forget data:/sub/a.jpg", "same:/sub/a.jpg->same:/b.jpg"]);
        Ok(())
    }

    #[test]
    fn library_views_reject_a_path_outside_the_requested_library() {
        assert!(roots().endpoint("sub", Path::new("/srv/data/a.jpg")).is_err());
        assert!(roots().endpoint("data", Path::new("/srv/data")).is_err(), "a Library's own root is not an Entry");
    }
}
