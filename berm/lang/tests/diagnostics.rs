#[test]
fn declarations_reject_invalid_tools() {
    let tests = trybuild::TestCases::new();
    tests.compile_fail("tests/ui/*.rs");
}
