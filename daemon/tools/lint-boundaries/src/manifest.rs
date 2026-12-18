use std::path::Path;

use anyhow::{Context as _, Result};

use crate::{finding::Finding, zone::Zone};

/// Checks the crate dependencies of a `Cargo.toml` against the same rules as the sources.
pub struct Manifest;

impl Manifest {
    const SECTIONS: [&'static str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];
    pub const GENERATED: &'static str = "omnius-pxna-interface";
    pub const ENTRYPOINT: &'static str = "omnius-pxna-daemon";

    pub fn check(relative: &Path, text: &str) -> Result<Vec<Finding>> {
        let value: toml::Table = toml::from_str(text).with_context(|| format!("failed to parse {}", relative.display()))?;
        let path = relative.to_string_lossy().replace('\\', "/");
        let owner = relative.parent().map(|parent| parent.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        let daemon = owner == "entrypoints/daemon";
        let engine = owner == Zone::ENGINE;
        let mut findings = Vec::new();
        for section in Self::SECTIONS {
            let Some(dependencies) = value.get(section).and_then(|value| value.as_table()) else {
                continue;
            };
            for name in dependencies.keys() {
                let (rule, dependency) = match name.as_str() {
                    Self::GENERATED if !daemon => ("generated models stay inside the daemon", Self::GENERATED),
                    Self::ENTRYPOINT => ("nothing depends on the daemon crate", Self::ENTRYPOINT),
                    _ => continue,
                };
                let rule = if engine { "the engine must not depend on an entrypoint" } else { rule };
                findings.push(Finding {
                    path: path.clone(),
                    dependency: dependency.to_string(),
                    line: 0,
                    rule,
                });
            }
        }
        Ok(findings)
    }
}
