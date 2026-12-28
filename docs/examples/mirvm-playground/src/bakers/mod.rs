//! Pure-Rust client-side media bakers compiled into the Playground WASM bundle:
//! - [`svg::encode_svg_vector_mirx`]: bounded SVG subset -> `ChunkType::VECTOR` `.mirx`
//! - [`font::encode_ttf_font_mirx`]: `.ttf`/`.otf` outline rasterizer -> `ChunkType::FONT` `.mirx`

pub mod font;
pub mod svg;
