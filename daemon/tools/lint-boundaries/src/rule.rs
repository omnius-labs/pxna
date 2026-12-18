use std::path::Path;

use crate::{finding::Finding, reference::Reference, zone::Zone};

/// The dependency rules of design.md §4.1, applied to the paths of one file.
pub struct Rule;

impl Rule {
    pub const GENERATED: &'static str = "omnius_pxna_interface";
    pub const ENTRYPOINT: &'static str = "omnius_pxna_daemon";
    pub const INTERFACE_MODULE: [&'static str; 2] = ["crate", "interface"];
    pub const REMOVED_MODULE: &'static str = "crate::service";

    pub fn check(relative: &Path, references: &[Reference]) -> Vec<Finding> {
        let zone = Zone::of(relative);
        let path = relative.to_string_lossy().replace('\\', "/");
        let mut findings = Vec::new();
        if Zone::is_removed_module(relative) {
            findings.push(Finding {
                path: path.clone(),
                dependency: Self::REMOVED_MODULE.to_string(),
                line: 0,
                rule: "the daemon has no service module; its workflows are use cases",
            });
        }
        for reference in references {
            let Some((rule, dependency)) = Self::violation(zone, reference) else { continue };
            findings.push(Finding {
                path: path.clone(),
                dependency: dependency.to_string(),
                line: reference.line,
                rule,
            });
        }
        findings
    }

    fn violation(zone: Zone, reference: &Reference) -> Option<(&'static str, &'static str)> {
        let generated = reference.starts_with(&[Self::GENERATED]);
        let entrypoint = reference.starts_with(&[Self::ENTRYPOINT]);
        match zone {
            Zone::Interface | Zone::UseCase | Zone::Daemon if reference.starts_with(&["crate", "service"]) => {
                Some(("the daemon has no service module; its workflows are use cases", Self::REMOVED_MODULE))
            }
            Zone::Interface => None,
            Zone::Engine if generated || entrypoint => Some(("the engine must not depend on an entrypoint", if generated { Self::GENERATED } else { Self::ENTRYPOINT })),
            Zone::UseCase if reference.starts_with(&Self::INTERFACE_MODULE) => Some(("a use case must not depend on the interface", "crate::interface")),
            _ if generated => Some(("generated models stay inside the interface", Self::GENERATED)),
            _ if entrypoint => Some(("nothing depends on the daemon crate", Self::ENTRYPOINT)),
            _ => None,
        }
    }
}
