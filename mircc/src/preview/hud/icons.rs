//! Zero-allocation compile-time 24×24 Studio vector icons.

use mirui::prelude::path;
use mirui::render::path::Path as VectorPath;
pub(crate) use mirui::ui::icons::IconAsset;

static STEP_PATH: VectorPath = path!(
    M 5 5 L 14 12 L 5 19 Z
    M 16 5 L 19 5 L 19 19 L 16 19 Z
);
static REFRESH_PATH: VectorPath = path!(
    M 20.5 12
    A 8.5 8.5 0 0 1 12 20.5
    A 8.5 8.5 0 0 1 3.5 12
    A 8.5 8.5 0 0 1 12 3.5
    L 12 1 L 18.5 5 L 12 9 L 12 6.5
    A 5.5 5.5 0 0 0 6.5 12
    A 5.5 5.5 0 0 0 12 17.5
    A 5.5 5.5 0 0 0 17.5 12
    Z
);
static MOON_PATH: VectorPath = path!(
    M 15 4 A 8 8 0 1 0 20 15 A 6 6 0 1 1 15 4 Z
);
static SUN_PATH: VectorPath = path!(
    M 12 7 A 5 5 0 1 0 12 17 A 5 5 0 1 0 12 7 Z
    M 11 2 L 13 2 L 13 5 L 11 5 Z
    M 11 19 L 13 19 L 13 22 L 11 22 Z
    M 2 11 L 5 11 L 5 13 L 2 13 Z
    M 19 11 L 22 11 L 22 13 L 19 13 Z
    M 4.2 5.6 L 5.6 4.2 L 7.8 6.4 L 6.4 7.8 Z
    M 19.8 5.6 L 18.4 4.2 L 16.2 6.4 L 17.6 7.8 Z
    M 4.2 18.4 L 5.6 19.8 L 7.8 17.6 L 6.4 16.2 Z
    M 19.8 18.4 L 18.4 19.8 L 16.2 17.6 L 17.6 16.2 Z
);
static VOLUME_ON_PATH: VectorPath = path!(
    M 3 9 L 7 9 L 12 4 L 12 20 L 7 15 L 3 15 Z
    M 15.9 8.1 A 5.5 5.5 0 0 1 15.9 15.9 L 14.5 14.5 A 3.5 3.5 0 0 0 14.5 9.5 Z
    M 18.4 5.6 A 9 9 0 0 1 18.4 18.4 L 16.9 16.9 A 7 7 0 0 0 16.9 7.1 Z
);
static VOLUME_OFF_PATH: VectorPath = path!(
    M 3 9 L 7 9 L 12 4 L 12 20 L 7 15 L 3 15 Z
    M 15.5 8.5 L 18 11 L 20.5 8.5 L 21.5 9.5 L 19 12 L 21.5 14.5 L 20.5 15.5 L 18 13 L 15.5 15.5 L 14.5 14.5 L 17 12 L 14.5 9.5 Z
);
static CAMERA_PATH: VectorPath = path!(
    M 4 7 L 8 7 L 10 4 L 14 4 L 16 7 L 20 7 L 20 19 L 4 19 Z
    M 12 9 A 4 4 0 1 0 12 17 A 4 4 0 1 0 12 9 Z
);
static LAYERS_PATH: VectorPath = path!(
    M 12 3 L 21 8 L 12 13 L 3 8 Z
    M 3 12 L 12 17 L 21 12 L 21 14 L 12 19 L 3 14 Z
    M 3 16 L 12 21 L 21 16 L 21 18 L 12 23 L 3 18 Z
);
static ALERT_PATH: VectorPath = path!(
    M 12 3 L 22 20 L 2 20 Z
    M 11 9 L 13 9 L 13 14 L 11 14 Z
    M 11 16 L 13 16 L 13 18 L 11 18 Z
);
static SLIDERS_PATH: VectorPath = path!(
    M 2 5 L 6 5 L 6 3 L 10 3 L 10 5 L 22 5 L 22 7 L 10 7 L 10 9 L 6 9 L 6 7 L 2 7 Z
    M 2 11 L 14 11 L 14 9 L 18 9 L 18 11 L 22 11 L 22 13 L 18 13 L 18 15 L 14 15 L 14 13 L 2 13 Z
    M 2 17 L 8 17 L 8 15 L 12 15 L 12 17 L 22 17 L 22 19 L 12 19 L 12 21 L 8 21 L 8 19 L 2 19 Z
);
static GRID_PATH: VectorPath = path!(
    M 3 3 L 10 3 L 10 10 L 3 10 Z
    M 14 3 L 21 3 L 21 10 L 14 10 Z
    M 3 14 L 10 14 L 10 21 L 3 21 Z
    M 14 14 L 21 14 L 21 21 L 14 21 Z
);
static ROTATE_PATH: VectorPath = path!(
    M 4 9 L 15 9 L 15 20 L 4 20 Z
    M 6 11 L 13 11 L 13 18 L 6 18 Z
    M 11 4 L 18 4 L 18 1.5 L 22 5 L 18 8.5 L 18 6 L 11 6 Z
);
static MODELS_PATH: VectorPath = path!(
    M 3 4 L 11 4 L 11 10 L 3 10 Z
    M 6 10 L 8 10 L 8 17 L 13 17 L 13 19 L 6 19 Z
    M 8 12 L 13 12 L 13 14 L 8 14 Z
    M 13 10 L 21 10 L 21 15 L 13 15 Z
    M 13 16 L 21 16 L 21 21 L 13 21 Z
);
static CHECK_MINI_PATH: VectorPath = path!(
    M 4.5 12.5 L 9.5 17.5 L 19.5 6.5 L 18 5 L 9.5 14.5 L 6 11 Z
);
static CLOSE_MINI_PATH: VectorPath = path!(
    M 6.5 5 L 12 10.5 L 17.5 5 L 19 6.5 L 13.5 12 L 19 17.5 L 17.5 19 L 12 13.5 L 6.5 19 L 5 17.5 L 10.5 12 L 5 6.5 Z
);
static OVERVIEW_PATH: VectorPath = path!(
    M 3 3 L 8 3 L 8 8 L 3 8 Z
    M 10 3 L 15 3 L 15 8 L 10 8 Z
    M 17 3 L 22 3 L 22 8 L 17 8 Z
    M 3 10 L 8 10 L 8 15 L 3 15 Z
    M 10 10 L 15 10 L 15 15 L 10 15 Z
    M 17 10 L 22 10 L 22 15 L 17 15 Z
    M 3 17 L 8 17 L 8 22 L 3 22 Z
    M 10 17 L 15 17 L 15 22 L 10 22 Z
    M 17 17 L 22 17 L 22 22 L 17 22 Z
);
static BACKDROP_PATH: VectorPath = path!(
    M 4 4 L 20 4 L 20 20 L 4 20 Z
    M 6 6 L 12 6 L 12 12 L 6 12 Z
    M 12 12 L 18 12 L 18 18 L 12 18 Z
);

// Abstract viewport form-factor icons matching Web `MirvmDevicePicker.vue`
// (strictly hardware-agnostic silhouettes, no chip/board branding).
static FRAME_FREE_PATH: VectorPath = path!(
    M 3.5 3.5 L 8.5 3.5 L 8.5 5.4 L 5.4 5.4 L 5.4 8.5 L 3.5 8.5 Z
    M 15.5 3.5 L 20.5 3.5 L 20.5 8.5 L 18.6 8.5 L 18.6 5.4 L 15.5 5.4 Z
    M 3.5 15.5 L 5.4 15.5 L 5.4 18.6 L 8.5 18.6 L 8.5 20.5 L 3.5 20.5 Z
    M 18.6 15.5 L 20.5 15.5 L 20.5 20.5 L 15.5 20.5 L 15.5 18.6 L 18.6 18.6 Z
    M 15.8 12.8 L 17.6 12.8 L 17.6 17.6 L 12.8 17.6 L 12.8 15.8 L 15.8 15.8 Z
);
static FRAME_COMPACT_PATH: VectorPath = path!(
    M 6 6 L 18 6 L 18 18 L 6 18 Z
    M 7.9 7.9 L 16.1 7.9 L 16.1 16.1 L 7.9 16.1 Z
    M 8.2 2.5 L 10.0 2.5 L 10.0 5.5 L 8.2 5.5 Z
    M 14.0 2.5 L 15.8 2.5 L 15.8 5.5 L 14.0 5.5 Z
    M 8.2 18.5 L 10.0 18.5 L 10.0 21.5 L 8.2 21.5 Z
    M 14.0 18.5 L 15.8 18.5 L 15.8 21.5 L 14.0 21.5 Z
    M 2.5 8.2 L 5.5 8.2 L 5.5 10.0 L 2.5 10.0 Z
    M 2.5 14.0 L 5.5 14.0 L 5.5 15.8 L 2.5 15.8 Z
    M 18.5 8.2 L 21.5 8.2 L 21.5 10.0 L 18.5 10.0 Z
    M 18.5 14.0 L 21.5 14.0 L 21.5 15.8 L 18.5 15.8 Z
);
static FRAME_WATCH_PATH: VectorPath = path!(
    M 9.0 2.6 L 15.0 2.6 L 15.0 4.4 L 9.0 4.4 Z
    M 9.0 19.6 L 15.0 19.6 L 15.0 21.4 L 9.0 21.4 Z
    M 12 4.8 A 7.2 7.2 0 1 0 12 19.2 A 7.2 7.2 0 1 0 12 4.8 Z
    M 12 6.8 A 5.2 5.2 0 1 1 12 17.2 A 5.2 5.2 0 1 1 12 6.8 Z
    M 19.2 10.2 L 20.6 10.2 L 20.6 13.8 L 19.2 13.8 Z
);
static FRAME_HANDHELD_PATH: VectorPath = path!(
    M 2.6 5.2 L 21.4 5.2 L 21.4 18.8 L 2.6 18.8 Z
    M 4.6 7.2 L 19.4 7.2 L 19.4 16.8 L 4.6 16.8 Z
    M 7.2 10.5 A 1.5 1.5 0 1 0 7.2 13.5 A 1.5 1.5 0 1 0 7.2 10.5 Z
    M 16.8 10.5 A 1.5 1.5 0 1 0 16.8 13.5 A 1.5 1.5 0 1 0 16.8 10.5 Z
);
static FRAME_BAR_PATH: VectorPath = path!(
    M 2.0 7.2 L 22.0 7.2 L 22.0 16.8 L 2.0 16.8 Z
    M 4.0 9.2 L 20.0 9.2 L 20.0 14.8 L 4.0 14.8 Z
);
static FRAME_SQUIRCLE_PATH: VectorPath = path!(
    M 6.5 3.2 L 17.5 3.2 A 3.3 3.3 0 0 1 20.8 6.5 L 20.8 17.5 A 3.3 3.3 0 0 1 17.5 20.8 L 6.5 20.8 A 3.3 3.3 0 0 1 3.2 17.5 L 3.2 6.5 A 3.3 3.3 0 0 1 6.5 3.2 Z
    M 7.4 5.2 L 16.6 5.2 A 2.2 2.2 0 0 1 18.8 7.4 L 18.8 16.6 A 2.2 2.2 0 0 1 16.6 18.8 L 7.4 18.8 A 2.2 2.2 0 0 1 5.2 16.6 L 5.2 7.4 A 2.2 2.2 0 0 1 7.4 5.2 Z
);
static FRAME_VRUNWAY_PATH: VectorPath = path!(
    M 12 2.2 A 5.6 5.6 0 0 1 17.6 7.8 L 17.6 16.2 A 5.6 5.6 0 0 1 6.4 16.2 L 6.4 7.8 A 5.6 5.6 0 0 1 12 2.2 Z
    M 12 4.2 A 3.6 3.6 0 0 0 8.4 7.8 L 8.4 16.2 A 3.6 3.6 0 0 0 15.6 16.2 L 15.6 7.8 A 3.6 3.6 0 0 0 12 4.2 Z
);
static FRAME_HRUNWAY_PATH: VectorPath = path!(
    M 7.8 6.4 L 16.2 6.4 A 5.6 5.6 0 0 1 16.2 17.6 L 7.8 17.6 A 5.6 5.6 0 0 1 7.8 6.4 Z
    M 7.8 8.4 A 3.6 3.6 0 0 0 7.8 15.6 L 16.2 15.6 A 3.6 3.6 0 0 0 16.2 8.4 Z
);
static DEVICE_LIVE_PATH: VectorPath = path!(
    M 5.5 3.5 L 18.5 3.5 A 2 2 0 0 1 20.5 5.5 L 20.5 18.5 A 2 2 0 0 1 18.5 20.5 L 5.5 20.5 A 2 2 0 0 1 3.5 18.5 L 3.5 5.5 A 2 2 0 0 1 5.5 3.5 Z
    M 6.5 5.5 L 17.5 5.5 L 17.5 18.5 L 6.5 18.5 Z
    M 12 9 A 3 3 0 1 0 12 15 A 3 3 0 1 0 12 9 Z
);
static XRAY_2D_PATH: VectorPath = path!(
    M 3 3 L 8.5 3 L 8.5 5 L 5 5 L 5 8.5 L 3 8.5 Z
    M 15.5 3 L 21 3 L 21 8.5 L 19 8.5 L 19 5 L 15.5 5 Z
    M 3 15.5 L 5 15.5 L 5 19 L 8.5 19 L 8.5 21 L 3 21 Z
    M 19 15.5 L 21 15.5 L 21 21 L 15.5 21 L 15.5 19 L 19 19 Z
    M 9.5 9.5 L 16.5 12.2 L 13.4 13.4 L 12.2 16.5 Z
);
static EXPLODE_3D_PATH: VectorPath = path!(
    M 12 2.5 L 21.5 7.5 L 12 12.5 L 2.5 7.5 Z
    M 2.5 11.8 L 12 16.8 L 21.5 11.8 L 21.5 13.8 L 12 18.8 L 2.5 13.8 Z
    M 2.5 16.2 L 12 21.2 L 21.5 16.2 L 21.5 18.2 L 12 23.2 L 2.5 18.2 Z
);
static SAFE_AREA_PATH: VectorPath = path!(
    M 3 3 L 21 3 L 21 21 L 3 21 Z
    M 5 5 L 19 5 L 19 19 L 5 19 Z
    M 7.5 7.5 L 16.5 7.5 L 16.5 16.5 L 7.5 16.5 Z
    M 9.2 9.2 L 14.8 9.2 L 14.8 14.8 L 9.2 14.8 Z
);
static WIREFRAME_PATH: VectorPath = path!(
    M 3 3 L 21 3 L 21 21 L 3 21 Z
    M 5 5 L 19 5 L 19 19 L 5 19 Z
    M 11 5 L 13 5 L 13 19 L 11 19 Z
    M 5 11 L 19 11 L 19 13 L 5 13 Z
);

pub(crate) const ICON_STEP: IconAsset = IconAsset::new(&STEP_PATH);
pub(crate) const ICON_REFRESH: IconAsset = IconAsset::new(&REFRESH_PATH);
pub(crate) const ICON_MOON: IconAsset = IconAsset::new(&MOON_PATH);
pub(crate) const ICON_SUN: IconAsset = IconAsset::new(&SUN_PATH);
pub(crate) const ICON_VOLUME_ON: IconAsset = IconAsset::new(&VOLUME_ON_PATH);
pub(crate) const ICON_VOLUME_OFF: IconAsset = IconAsset::new(&VOLUME_OFF_PATH);
pub(crate) const ICON_CAMERA: IconAsset = IconAsset::new(&CAMERA_PATH);
pub(crate) const ICON_LAYERS: IconAsset = IconAsset::new(&LAYERS_PATH);
pub(crate) const ICON_ALERT: IconAsset = IconAsset::new(&ALERT_PATH);
pub(crate) const ICON_INSPECTOR: IconAsset = IconAsset::new(&SLIDERS_PATH);
pub(crate) const ICON_GRID: IconAsset = IconAsset::new(&GRID_PATH);
pub(crate) const ICON_ROTATE: IconAsset = IconAsset::new(&ROTATE_PATH);
pub(crate) const ICON_MODELS: IconAsset = IconAsset::new(&MODELS_PATH);
pub(crate) const ICON_CHECK_MINI: IconAsset = IconAsset::new(&CHECK_MINI_PATH);
pub(crate) const ICON_CLOSE_MINI: IconAsset = IconAsset::new(&CLOSE_MINI_PATH);
pub(crate) const ICON_OVERVIEW: IconAsset = IconAsset::new(&OVERVIEW_PATH);
pub(crate) const ICON_BACKDROP: IconAsset = IconAsset::new(&BACKDROP_PATH);
pub(crate) const ICON_FRAME_FREE: IconAsset = IconAsset::new(&FRAME_FREE_PATH);
pub(crate) const ICON_FRAME_COMPACT: IconAsset = IconAsset::new(&FRAME_COMPACT_PATH);
pub(crate) const ICON_FRAME_WATCH: IconAsset = IconAsset::new(&FRAME_WATCH_PATH);
pub(crate) const ICON_FRAME_HANDHELD: IconAsset = IconAsset::new(&FRAME_HANDHELD_PATH);
pub(crate) const ICON_FRAME_BAR: IconAsset = IconAsset::new(&FRAME_BAR_PATH);
pub(crate) const ICON_FRAME_SQUIRCLE: IconAsset = IconAsset::new(&FRAME_SQUIRCLE_PATH);
pub(crate) const ICON_FRAME_VRUNWAY: IconAsset = IconAsset::new(&FRAME_VRUNWAY_PATH);
pub(crate) const ICON_FRAME_HRUNWAY: IconAsset = IconAsset::new(&FRAME_HRUNWAY_PATH);
pub(crate) const ICON_DEVICE_LIVE: IconAsset = IconAsset::new(&DEVICE_LIVE_PATH);
pub(crate) const ICON_XRAY_2D: IconAsset = IconAsset::new(&XRAY_2D_PATH);
pub(crate) const ICON_EXPLODE_3D: IconAsset = IconAsset::new(&EXPLODE_3D_PATH);
pub(crate) const ICON_SAFE_AREA: IconAsset = IconAsset::new(&SAFE_AREA_PATH);
pub(crate) const ICON_WIREFRAME: IconAsset = IconAsset::new(&WIREFRAME_PATH);
