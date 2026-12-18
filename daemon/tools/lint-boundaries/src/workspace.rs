use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use walkdir::WalkDir;

use crate::{finding::Finding, manifest::Manifest, reference::ReferenceCollector, rule::Rule, zone::Zone};

/// The hand-written crates of the daemon workspace, scanned from its root.
pub struct Workspace {
    root: PathBuf,
}

impl Workspace {
    const CRATE_ROOTS: [&'static str; 4] = ["entrypoints/daemon", "entrypoints/tray", "modules", "tools"];

    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
        }
    }

    pub fn scan(&self) -> Result<Vec<Finding>> {
        let mut findings = Vec::new();
        for crate_root in Self::CRATE_ROOTS {
            let base = self.root.join(crate_root);
            if !base.exists() {
                continue;
            }
            let mut walker = WalkDir::new(&base).sort_by_file_name().into_iter();
            while let Some(entry) = walker.next() {
                let entry = entry?;
                if entry.file_type().is_dir() {
                    if entry.file_name() == "target" {
                        walker.skip_current_dir();
                    }
                    continue;
                }
                let relative = entry.path().strip_prefix(&self.root).unwrap_or(entry.path());
                match entry.path().extension().and_then(OsStr::to_str) {
                    Some("rs") => findings.extend(Self::scan_source(relative, &fs::read_to_string(entry.path())?)?),
                    Some("toml") if entry.file_name() == "Cargo.toml" => findings.extend(Manifest::check(relative, &fs::read_to_string(entry.path())?)?),
                    _ => {}
                }
            }
        }
        findings.sort();
        findings.dedup();
        Ok(findings)
    }

    pub fn scan_source(relative: &Path, text: &str) -> Result<Vec<Finding>> {
        let file = syn::parse_file(text).with_context(|| format!("failed to parse {}", relative.display()))?;
        let references = ReferenceCollector::collect(&file, Zone::module_path(relative));
        Ok(Rule::check(relative, &references))
    }
}
