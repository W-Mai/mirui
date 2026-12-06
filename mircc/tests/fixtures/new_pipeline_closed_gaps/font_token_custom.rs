// `FontToken::custom` names a custom font by a static key, and
// `OffscreenRender::default` is the default offscreen layer, as native.
// Native: 1 + 10 + 100 + 1000 = 1111.
// expect: 1111
use mirui::render::font::FontToken;
use mirui::ui::offscreen::OffscreenRender;

const BRAND: FontToken = FontToken::custom("brand");

fn probe() -> i32 {
    let same = BRAND == FontToken::custom("brand");
    let other = BRAND != FontToken::custom("mono");
    let custom = matches!(FontToken::custom("x"), FontToken::Custom(_));
    let layer = OffscreenRender::default();
    let default = layer.opacity == OffscreenRender::new().opacity;
    same as i32 + 10 * other as i32 + 100 * custom as i32 + 1000 * default as i32
}
