//! Fixtures for the checker: each forbidden edge fails, and the permitted calls pass.

use std::{collections::BTreeSet, path::Path};

use crate::{finding::Finding, manifest::Manifest, workspace::Workspace};

const INTERFACE: &str = "entrypoints/daemon/src/interface/features/entries.rs";
const USE_CASE: &str = "entrypoints/daemon/src/usecase/mutation/operation.rs";
const OLD_ROOT: &str = "entrypoints/daemon/src/service/listing.rs";
const DAEMON: &str = "entrypoints/daemon/src/executor.rs";
const ENGINE: &str = "modules/engine/src/service/storage.rs";

struct Fixture;

impl Fixture {
    fn scan(path: &str, text: &str) -> Vec<Finding> {
        Workspace::scan_source(Path::new(path), text).expect("the fixture parses")
    }

    fn dependencies(findings: &[Finding]) -> Vec<&str> {
        findings.iter().map(|finding| finding.dependency.as_str()).collect::<BTreeSet<_>>().into_iter().collect()
    }
}

#[test]
fn the_interface_may_use_generated_models_test() {
    let text = "use omnius_pxna_interface::{models, types::Nullable};\nfn f(_: omnius_pxna_interface::models::Problem) {}";
    assert!(Fixture::scan(INTERFACE, text).is_empty());
}

#[test]
fn generated_models_outside_the_interface_are_rejected_test() {
    for text in [
        "use omnius_pxna_interface::models;",
        "use omnius_pxna_interface::{models, types::Nullable};",
        "use omnius_pxna_interface as api;",
        "use ::omnius_pxna_interface::models::Entry;",
        "pub use omnius_pxna_interface::models::Operation;",
        "extern crate omnius_pxna_interface;",
        "fn f(_: omnius_pxna_interface::models::Problem) {}",
        "fn f() { let _ = omnius_pxna_interface::models::Problem::default(); }",
        "fn f() { let _ = format!(\"{:?}\", omnius_pxna_interface::models::ErrorKind::NotFound); }",
        "#[cfg(test)]\nmod tests {\n    use omnius_pxna_interface::models;\n}",
        "mod outer {\n    mod inner {\n        use omnius_pxna_interface::models;\n    }\n}",
    ] {
        for path in [USE_CASE, DAEMON] {
            let findings = Fixture::scan(path, text);
            assert_eq!(Fixture::dependencies(&findings), ["omnius_pxna_interface"], "{path}: {text}");
        }
    }
}

#[test]
fn use_cases_must_not_reach_the_interface_test() {
    for text in [
        "use crate::interface::ApiServer;",
        "use crate::{interface::ApiServer, prelude::*};",
        "use crate::interface;",
        "use super::super::super::interface::ApiServer;",
        "fn f(_: crate::interface::ApiServer) {}",
        "mod tests {\n    use super::super::super::super::interface::test_support::fixture;\n}",
    ] {
        let path = "entrypoints/daemon/src/usecase/mutation/operation.rs";
        let findings = Fixture::scan(path, text);
        assert_eq!(Fixture::dependencies(&findings), ["crate::interface"], "{text}");
    }
}

#[test]
fn permitted_calls_pass_test() {
    let engine_call = "use omnius_pxna_engine::service::StorageService;\nuse crate::prelude::*;\nuse super::observer::ListingObserver;\nuse crate::usecase::listing::Scope;";
    assert!(Fixture::scan(USE_CASE, engine_call).is_empty());
    assert!(Fixture::scan(DAEMON, "use crate::interface::ApiServer;\nuse crate::usecase::update::UpdateService;").is_empty());
    assert!(Fixture::scan(INTERFACE, "use crate::usecase::listing::FolderQuery;\nuse omnius_pxna_engine::model::Entry;").is_empty());
    assert!(Fixture::scan(USE_CASE, "use super::scope::LibraryMutation;\nmod tests {\n    use super::*;\n}").is_empty());
}

#[test]
fn the_engine_must_not_depend_on_an_entrypoint_test() {
    for text in [
        "use omnius_pxna_daemon::config::DaemonConfig;",
        "use omnius_pxna_interface::models;",
        "fn f(_: omnius_pxna_interface::models::Problem) {}",
        "use omnius_pxna_daemon as daemon;",
    ] {
        assert_eq!(Fixture::scan(ENGINE, text).len(), 1, "{text}");
    }
    assert!(Fixture::scan(ENGINE, "use crate::service::StorageService;\nuse omnius_core_base::clock::Clock;").is_empty());
}

#[test]
fn manifests_follow_the_same_rules_test() {
    let engine = Manifest::check(
        Path::new("modules/engine/Cargo.toml"),
        "[dependencies]\nomnius-pxna-daemon = { path = \"../../entrypoints/daemon\" }\n[dev-dependencies]\nomnius-pxna-interface = { path = \"x\" }\n",
    )
    .expect("parses");
    assert_eq!(Fixture::dependencies(&engine), ["omnius-pxna-daemon", "omnius-pxna-interface"]);
    let tray = Manifest::check(Path::new("entrypoints/tray/Cargo.toml"), "[dependencies]\nomnius-pxna-interface = { path = \"x\" }\n").expect("parses");
    assert_eq!(Fixture::dependencies(&tray), ["omnius-pxna-interface"]);
    let daemon = Manifest::check(
        Path::new("entrypoints/daemon/Cargo.toml"),
        "[dependencies]\nomnius-pxna-interface = { path = \"x\" }\nomnius-pxna-engine = { path = \"y\" }\n",
    )
    .expect("parses");
    assert!(daemon.is_empty());
    let loop_back = Manifest::check(Path::new("entrypoints/daemon/Cargo.toml"), "[dependencies]\nomnius-pxna-daemon = { path = \"x\" }\n").expect("parses");
    assert_eq!(Fixture::dependencies(&loop_back), ["omnius-pxna-daemon"]);
}

#[test]
fn a_restored_service_root_is_rejected_test() {
    assert_eq!(Fixture::dependencies(&Fixture::scan(OLD_ROOT, "fn f() {}")), ["crate::service"], "a file in the old root");
    assert_eq!(
        Fixture::dependencies(&Fixture::scan("entrypoints/daemon/src/service.rs", "pub mod listing;")),
        ["crate::service"]
    );
    for path in [USE_CASE, DAEMON, INTERFACE] {
        assert_eq!(
            Fixture::dependencies(&Fixture::scan(path, "use crate::service::listing::Scope;")),
            ["crate::service"],
            "{path}"
        );
        assert_eq!(
            Fixture::dependencies(&Fixture::scan(path, "use crate::{service::listing::Scope, prelude::*};")),
            ["crate::service"],
            "{path}"
        );
    }
}

#[test]
fn a_generated_import_in_a_use_case_is_rejected_even_through_an_alias_test() {
    let text = "use omnius_pxna_interface as api;\nfn f(_: api::models::Problem) {}";
    assert_eq!(Fixture::dependencies(&Fixture::scan(USE_CASE, text)), ["omnius_pxna_interface"]);
}
