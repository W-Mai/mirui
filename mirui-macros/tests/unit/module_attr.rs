use super::*;

#[test]
fn mirx_embedded_module_accepts_empty_inline_block_on_stable() {
    let out = expand_module(
        quote!("assets/watch_face.mirx"),
        quote!(
            pub mod watch_face {}
        ),
    )
    .expect("expand empty inline module");
    let rendered = out.to_string();
    assert!(rendered.contains("MODULE_NAME"));
    assert!(rendered.contains("\"watch_face\""));
    assert!(rendered.contains("MIRX_PATH"));
    assert!(rendered.contains("\"assets/watch_face.mirx\""));
    assert!(rendered.contains("include_bytes"));
}

#[test]
fn mirx_embedded_module_rejects_non_empty_body() {
    let err = expand_module(
        quote!("assets/watch_face.mirx"),
        quote!(
            pub mod watch_face {
                pub fn extra() {}
            }
        ),
    )
    .expect_err("non-empty body must be rejected");
    assert!(err.to_string().contains("empty module body"));
}
