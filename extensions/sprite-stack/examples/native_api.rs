//! Write this crate's API description file for `mircc --extension <file>`.
//!
//! `cargo run -p mirui-sprite-stack --example native_api -- <out.mrapi>`

fn main() -> std::io::Result<()> {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "mirui_sprite_stack.mrapi".into());
    mirui::api::write_description_file::<mirui_sprite_stack::SpriteStackApi>(&path)?;
    println!("{path}");
    Ok(())
}
