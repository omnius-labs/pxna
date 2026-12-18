//! That a caller outside the engine cannot hold a mutation scope, add an observer late, choose a queue or call a raw writer,
//! and that a client of the typed features still compiles (Library Mutation Design §2).

#[test]
fn architecture_visibility_expected_diagnostics_for_every_forbidden_call_and_a_valid_client_test() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/visibility/valid_client.rs");
    cases.compile_fail("tests/visibility/scope_cannot_be_held.rs");
    cases.compile_fail("tests/visibility/observer_cannot_be_added_late.rs");
    cases.compile_fail("tests/visibility/queue_cannot_be_chosen.rs");
    cases.compile_fail("tests/visibility/raw_writers_are_hidden.rs");
    cases.compile_fail("tests/visibility/raw_library_writes_are_closed.rs");
    cases.compile_fail("tests/visibility/metadata_writers_are_hidden.rs");
}
