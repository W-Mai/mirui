//! Native items left out of the API description on purpose, with what
//! typed code does instead. Naming one is an error whose help says so.
//!
//! The framework keeps the same lists beside the items
//! (`mirui::render::command::UNDESCRIBED`, the variants of `DrawCommand`,
//! and `mirui::ui::view::PAINT_UNDESCRIBED`, the methods of `PaintCtx`);
//! a test of the compiler checks the two agree.

/// `(namespace, type, item, help)`.
pub const ITEMS: &[(&str, &str, &str, &str)] = &[
    (
        "mirui",
        "DrawCommand",
        "GlyphRun",
        "shaped glyphs and fonts have no form in typed code; draw text with a `Text` widget",
    ),
    (
        "mirui",
        "DrawCommand",
        "PosedGlyphRun",
        "posed glyphs and fonts have no form in typed code; draw text along a path with a `Text` widget and `TextPath`",
    ),
    (
        "mirui",
        "DrawCommand",
        "Blit",
        "textures have no form in typed code; show an image with an `Image` widget",
    ),
    (
        "mirui",
        "PaintCtx",
        "poll_draw",
        "every command typed code builds is ready when drawn; draw it with `draw`",
    ),
];

/// The help for `item` of the described type `namespace::ty`, when it is
/// left out on purpose.
pub fn help(namespace: &str, ty: &str, item: &str) -> Option<&'static str> {
    ITEMS
        .iter()
        .find(|(n, t, i, _)| (*n, *t, *i) == (namespace, ty, item))
        .map(|(.., help)| *help)
}
