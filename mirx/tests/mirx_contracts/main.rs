//! Consolidated compile-time contract suite for `mirx`.

#[test]
fn mirx_compile_contracts() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/public_api_fail/*.rs");
}
