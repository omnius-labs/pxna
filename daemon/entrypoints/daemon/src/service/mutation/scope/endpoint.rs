use std::{collections::BTreeSet, fs::Metadata, time::SystemTime};

use omnius_pxna_engine::service::FileIdentity;

use super::*;

#[derive(Clone)]
pub(super) struct Identity {
    path: PathBuf,
    entry: FileIdentity,
    contents: Option<(u64, SystemTime)>,
    pub(super) folder: bool,
    pub(super) link: bool,
}

impl Identity {
    pub(super) fn new(path: &Path, meta: &Metadata) -> Result<Self> {
        Ok(Self {
            path: path.to_owned(),
            entry: FileIdentity::from_metadata(meta),
            contents: if meta.is_dir() {
                None
            } else {
                Some((meta.len(), meta.modified().map_err(LibraryMutationService::io_error)?))
            },
            folder: meta.is_dir(),
            link: meta.is_symlink(),
        })
    }

    pub(super) async fn read(path: &Path) -> Result<Self> {
        let meta = tokio::fs::symlink_metadata(path).await.map_err(LibraryMutationService::io_error)?;
        Self::new(path, &meta)
    }

    pub(super) async fn check(&self) -> Result<()> {
        let now = Self::read(&self.path).await?;
        if now.entry != self.entry || now.contents != self.contents {
            return Err(Error::new(ErrorKind::SourceChanged));
        }
        Ok(())
    }
}

/// Keep the directory chain selected by the walk, even across a long copy or a merge.
#[derive(Clone)]
struct Parent {
    path: PathBuf,
    relative: PathBuf,
    physical: PathBuf,
    chain: Vec<Identity>,
}

impl Parent {
    async fn open(root: &Path, path: &Path) -> Result<Self> {
        let mut chain = Vec::new();
        let mut current = root.to_owned();
        let suffix = path.strip_prefix(root).map_err(|_| Error::new(ErrorKind::InvalidInput))?;
        chain.push(Identity::read(root).await?);
        for part in suffix {
            current.push(part);
            chain.push(Identity::read(&current).await?);
        }
        let physical = tokio::fs::canonicalize(path).await.map_err(LibraryMutationService::io_error)?;
        let actual = Identity::read(&physical).await?;
        if !actual.folder {
            return Err(Error::new(ErrorKind::ReadOnly).with_message("cannot modify inside a file or archive"));
        }
        if physical != path {
            chain.push(actual);
        }
        Ok(Self {
            path: path.to_owned(),
            relative: suffix.to_owned(),
            physical,
            chain,
        })
    }

    async fn check(&self) -> Result<()> {
        for ancestor in &self.chain {
            ancestor.check().await?;
        }
        if tokio::fs::canonicalize(&self.path).await.map_err(LibraryMutationService::io_error)? != self.physical {
            return Err(Error::new(ErrorKind::SourceChanged));
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Target {
    pub(super) library: String,
    pub(super) path: PathBuf,
    parent: Parent,
}

impl Target {
    pub(super) async fn new(library: &LibraryConfig, path: &Path) -> Result<Self> {
        let parent = path.parent().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
        let parent = Parent::open(&library.path, parent).await?;
        Ok(Self {
            library: library.id.clone(),
            path: path.to_owned(),
            parent,
        })
    }

    pub(super) async fn check(&self) -> Result<()> {
        self.parent.check().await
    }

    pub(super) fn named(&self, name: &str) -> Self {
        Self {
            path: self.path.with_file_name(name),
            ..self.clone()
        }
    }

    pub(super) fn nested(&self) -> Result<NestedPathBuf> {
        LibraryMutationService::nested(&self.path)
    }

    pub(super) fn directory(&self, identity: Identity) -> Result<Directory> {
        if !identity.folder || identity.path != self.path {
            return Err(Error::new(ErrorKind::SourceChanged));
        }
        let mut chain = self.parent.chain.clone();
        chain.push(identity);
        let name = self.path.file_name().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
        let physical = self.parent.physical.join(name);
        Ok(Directory {
            target: self.clone(),
            parent: Parent {
                path: self.path.clone(),
                relative: self.parent.relative.join(name),
                physical,
                chain,
            },
        })
    }

    pub(super) fn endpoint(&self, roots: &[Root], actual: &Path, subtree: bool) -> Endpoint {
        // Publication can choose another leaf, but never a different parent.
        let name = actual.file_name().unwrap_or_default();
        let physical = self.parent.physical.join(name);
        let requested = (self.library.clone(), Root::relative(&self.parent.relative.join(name)));
        let mut views = BTreeSet::from([requested.clone()]);
        for root in roots {
            if let Ok(path) = physical.strip_prefix(&root.physical) {
                views.insert((root.id.clone(), Root::relative(path)));
            } else if subtree && root.physical.starts_with(&physical) {
                views.insert((root.id.clone(), "/".to_owned()));
            }
        }
        Endpoint { requested, physical, views }
    }
}

pub(crate) struct Directory {
    pub(super) target: Target,
    parent: Parent,
}

impl Directory {
    pub(crate) fn child(&self, name: &str) -> Result<Target> {
        let relative = LibraryRelativePath::parse(name)?;
        if relative.segments().len() != 1 || relative.segments()[0] != name {
            return Err(Error::new(ErrorKind::InvalidInput));
        }
        Ok(Target {
            library: self.target.library.clone(),
            path: self.target.path.join(name),
            parent: self.parent.clone(),
        })
    }

    pub(super) async fn check(&self) -> Result<()> {
        self.parent.check().await
    }
}

/// A read handle plus the identity selected during preflight or child enumeration.
pub(crate) struct Source {
    pub(crate) resolved: ResolvedStoragePath,
    pub(super) local: Option<(Target, Identity)>,
    archive: Option<Identity>,
}

impl Source {
    pub(super) async fn open(library: &LibraryConfig, resolved: ResolvedStoragePath) -> Result<Self> {
        let path = Path::new(resolved.path().iter().next().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?);
        let identity = Identity::read(path).await?;
        let (local, archive) = if resolved.path().rank() == 0 {
            (Some((Target::new(library, path).await?, identity)), None)
        } else {
            (None, Some(identity))
        };
        Ok(Self { resolved, local, archive })
    }

    pub(crate) async fn child(&self, resolved: ResolvedStoragePath, name: &str) -> Result<Self> {
        let local = if let Some((target, identity)) = &self.local {
            let child = target.directory(identity.clone())?.child(name)?;
            let identity = Identity::read(&child.path).await?;
            Some((child, identity))
        } else {
            None
        };
        Ok(Self {
            resolved,
            local,
            archive: self.archive.clone(),
        })
    }

    pub(super) fn writable(&self) -> Result<&(Target, Identity)> {
        self.local.as_ref().ok_or_else(|| Error::new(ErrorKind::ReadOnly))
    }

    pub(super) async fn check(&self) -> Result<()> {
        if let Some((target, identity)) = &self.local {
            target.check().await?;
            identity.check().await?;
        }
        if let Some(archive) = &self.archive {
            archive.check().await?;
        }
        Ok(())
    }
}

pub(super) struct Root {
    id: String,
    physical: PathBuf,
}

impl Root {
    pub(super) async fn resolve(libraries: &[LibraryConfig]) -> Vec<Self> {
        let mut roots = Vec::new();
        for library in libraries {
            let physical = tokio::fs::canonicalize(&library.path).await.unwrap_or_else(|_| library.path.clone());
            roots.push(Self { id: library.id.clone(), physical });
        }
        roots
    }

    fn relative(path: &Path) -> String {
        format!("/{}", path.to_string_lossy().replace('\\', "/"))
    }
}

#[derive(Debug, Clone)]
pub(super) struct Endpoint {
    pub(super) requested: (String, String),
    pub(super) physical: PathBuf,
    pub(super) views: BTreeSet<(String, String)>,
}

impl Identity {
    pub(super) fn kind(&self) -> FsEntryKind {
        if self.folder {
            FsEntryKind::Dir
        } else if self.link {
            FsEntryKind::Link
        } else {
            FsEntryKind::File
        }
    }
}

impl Directory {
    pub(crate) fn path(&self) -> Result<NestedPathBuf> {
        self.target.nested()
    }
}
