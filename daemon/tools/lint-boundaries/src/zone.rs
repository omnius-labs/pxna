use std::path::Path;

/// The part of the workspace a source file belongs to, which decides what it may depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    /// The daemon's `interface` module, the only place where generated models may appear.
    Interface,
    /// The daemon's use cases, the `usecase` module.
    UseCase,
    /// The rest of the daemon: startup, configuration, error types and process lifetime.
    Daemon,
    Engine,
    Other,
}

impl Zone {
    pub const DAEMON_SRC: &'static str = "entrypoints/daemon/src";
    pub const ENGINE: &'static str = "modules/engine";
    pub const USE_CASE_MODULE: &'static str = "usecase";
    /// The module that use cases replaced. A file in it brings the old root back.
    pub const REMOVED_MODULE: &'static str = "service";

    /// Classifies a path relative to the workspace root, with `/` as the separator.
    pub fn of(relative: &Path) -> Self {
        let text = relative.to_string_lossy().replace('\\', "/");
        if let Some(inside) = text.strip_prefix(Self::DAEMON_SRC).and_then(|rest| rest.strip_prefix('/')) {
            let module = inside.split('/').next().unwrap_or_default().trim_end_matches(".rs");
            return match module {
                "interface" => Self::Interface,
                Self::USE_CASE_MODULE => Self::UseCase,
                _ => Self::Daemon,
            };
        }
        if text.starts_with("entrypoints/daemon/") {
            return Self::Daemon;
        }
        if text.starts_with(Self::ENGINE) {
            return Self::Engine;
        }
        Self::Other
    }

    /// Whether the file is in the module that use cases replaced.
    pub fn is_removed_module(relative: &Path) -> bool {
        let text = relative.to_string_lossy().replace('\\', "/");
        text.strip_prefix(Self::DAEMON_SRC)
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|inside| inside.split('/').next().unwrap_or_default().trim_end_matches(".rs") == Self::REMOVED_MODULE)
    }

    /// The module path of a file below `src/`, which resolves `self` and `super`.
    pub fn module_path(relative: &Path) -> Vec<String> {
        let text = relative.to_string_lossy().replace('\\', "/");
        let Some(inside) = text.split("/src/").nth(1) else {
            return Vec::new();
        };
        let mut segments = inside.trim_end_matches(".rs").split('/').map(str::to_string).collect::<Vec<_>>();
        if matches!(segments.last().map(String::as_str), Some("main" | "lib" | "mod")) {
            segments.pop();
        }
        segments
    }
}
