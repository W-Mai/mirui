use super::*;
use crate::app::App;
use crate::render::font::FontProvider;
use crate::render::font::mirx::MirxFontProvider;
use mirx::font::FontRepresentationKind;

const TWIN_SOURCE: &str = concat!(
    include_str!("../../../../src/gallery/play/twin/mod.rs"),
    "\n",
    include_str!("../../../../src/gallery/play/twin/chapters.rs"),
    "\n",
    include_str!("../../../../src/gallery/play/twin/types.rs"),
    "\n",
    include_str!("../../../../src/gallery/play/twin/rules.rs"),
    "\n",
    include_str!("../../../../src/gallery/play/twin/solver.rs"),
    "\n",
    include_str!("../../../../src/gallery/play/twin/model.rs"),
    "\n",
    include_str!("twin/tests.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/twin_beacons.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/twin_beacons/style.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/twin_beacons/state.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/twin_beacons/render.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/twin_beacons/input.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/twin_beacons/shell.rs"),
    "\n",
    include_str!("../demos/twin_beacons/tests.rs"),
);

const FOLD_SOURCE: &str = concat!(
    include_str!("../../../../src/gallery/play/fold/mod.rs"),
    "\n",
    include_str!("../../../../src/gallery/play/fold/chapters.rs"),
    "\n",
    include_str!("../../../../src/gallery/play/fold/types.rs"),
    "\n",
    include_str!("../../../../src/gallery/play/fold/rules.rs"),
    "\n",
    include_str!("../../../../src/gallery/play/fold/solver.rs"),
    "\n",
    include_str!("../../../../src/gallery/play/fold/model.rs"),
    "\n",
    include_str!("fold/tests.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/folding_ark.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/folding_ark/style.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/folding_ark/state.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/folding_ark/render.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/folding_ark/input.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/folding_ark/shell.rs"),
    "\n",
    include_str!("../demos/folding_ark/tests.rs"),
);

const PICTURE_SOURCE: &str = concat!(
    include_str!("../../../../src/gallery/play/picture/mod.rs"),
    "\n",
    include_str!("../../../../src/gallery/play/picture/chapters.rs"),
    "\n",
    include_str!("../../../../src/gallery/play/picture/types.rs"),
    "\n",
    include_str!("../../../../src/gallery/play/picture/model.rs"),
    "\n",
    include_str!("picture/tests.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/atlas_restoration.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/atlas_restoration/style.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/atlas_restoration/geometry.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/atlas_restoration/state.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/atlas_restoration/render.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/atlas_restoration/input.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/atlas_restoration/persistence.rs"),
    "\n",
    include_str!("../../../../src/gallery/demos/atlas_restoration/shell.rs"),
    "\n",
    include_str!("../demos/atlas_restoration/tests.rs"),
);

/// UI sources of the other games. Only their string literals are
/// checked, so comments may use any character.
const GAME_SOURCES: &[&str] = &[
    include_str!("../../../../src/gallery/play/expeditions/words.rs"),
    include_str!("../../../../src/gallery/demos/lumen_lab.rs"),
    include_str!("../../../../src/gallery/demos/lumen_lab/shell.rs"),
    include_str!("../../../../src/gallery/play/lumen/types.rs"),
    include_str!("../../../../src/gallery/play/lumen/levels.rs"),
    include_str!("../../../../src/gallery/demos/pixel_loom/render.rs"),
    include_str!("../../../../src/gallery/demos/pixel_loom/shell.rs"),
    include_str!("../../../../src/gallery/demos/pixel_loom/style.rs"),
    include_str!("../../../../src/gallery/play/pixel/types.rs"),
    include_str!("../../../../src/gallery/demos/moss_study/render.rs"),
    include_str!("../../../../src/gallery/demos/moss_study/shell.rs"),
    include_str!("../../../../src/gallery/demos/pocket_post/render.rs"),
    include_str!("../../../../src/gallery/demos/pocket_post/shell.rs"),
    include_str!("../../../../src/gallery/play/post/data.rs"),
    include_str!("../../../../src/gallery/demos/logic_circuit/render.rs"),
    include_str!("../../../../src/gallery/demos/logic_circuit/shell.rs"),
    include_str!("../../../../src/gallery/play/circuit/tasks.rs"),
    include_str!("../../../../src/gallery/play/circuit/types.rs"),
    include_str!("../../../../src/gallery/demos/module_factory/render.rs"),
    include_str!("../../../../src/gallery/demos/module_factory/shell.rs"),
    include_str!("../../../../src/gallery/demos/module_factory/text.rs"),
    include_str!("../../../../src/gallery/play/factory/missions.rs"),
    include_str!("../../../../src/gallery/play/factory/types.rs"),
    include_str!("../../../../src/gallery/demos/orbital_mission/render.rs"),
    include_str!("../../../../src/gallery/demos/orbital_mission/shell.rs"),
    include_str!("../../../../src/gallery/play/orbit/missions.rs"),
    include_str!("../../../../src/gallery/demos/tidal_atlas/render.rs"),
    include_str!("../../../../src/gallery/demos/tidal_atlas/shell.rs"),
    include_str!("../../../../src/gallery/play/tidal/goals.rs"),
    include_str!("../../../../src/gallery/play/tidal/types.rs"),
    include_str!("../../../../src/gallery/demos/echo_walker/render.rs"),
    include_str!("../../../../src/gallery/demos/echo_walker/shell.rs"),
];

const MARBLE_SOURCES: &[&str] = &[
    include_str!("../../../../src/gallery/demos/marble_play.rs"),
    include_str!("../../../../src/gallery/demos/marble_play/inspector.rs"),
    include_str!("../../../../src/gallery/demos/marble_play/scenes.rs"),
    include_str!("../../../../src/gallery/demos/marble_play/settings.rs"),
    include_str!("../../../../src/gallery/demos/marble_play/shell.rs"),
    include_str!("../../../../src/gallery/demos/marble_play/audio.rs"),
    include_str!("../../../../src/gallery/play/marble/model.rs"),
    include_str!("../../../../src/gallery/play/marble/physics.rs"),
    include_str!("../../../../src/gallery/play/marble/presets.rs"),
    include_str!("../../../../src/gallery/play/marble/transport.rs"),
    include_str!("../../../../src/gallery/play/marble/types.rs"),
];

/// Yields the characters inside the string literals of `source`,
/// skipping line comments and character literals.
fn literal_chars(source: &str) -> impl Iterator<Item = char> + '_ {
    source.lines().flat_map(|line| {
        let mut inside = false;
        let mut escaped = false;
        let mut previous = ' ';
        line.chars().filter(move |&scalar| {
            let keep = if inside {
                if escaped {
                    escaped = false;
                    false
                } else if scalar == '\\' {
                    escaped = true;
                    false
                } else if scalar == '"' {
                    inside = false;
                    false
                } else {
                    true
                }
            } else {
                if scalar == '/' && previous == '/' {
                    inside = false;
                    previous = '\n';
                    return false;
                }
                if scalar == '"' && previous != '\'' && previous != '\n' {
                    inside = true;
                }
                false
            };
            if previous != '\n' {
                previous = scalar;
            }
            keep
        })
    })
}

#[test]
fn play_font_draws_every_game_string() {
    check_game_strings(PIXEL_FONT_BYTES, GAME_SOURCES);
    check_game_strings(GAME_LABELS, GAME_SOURCES);
    check_game_strings(
        include_bytes!("../../../../src/gallery/demos/assets/marble_play/labels.mirx"),
        MARBLE_SOURCES,
    );
}

fn check_game_strings(bytes: &'static [u8], sources: &[&str]) {
    let provider = MirxFontProvider::from_mirx(bytes, &mirx::reader::PayloadLimits::HOST).unwrap();
    for (index, source) in sources.iter().enumerate() {
        for scalar in literal_chars(source).filter(|scalar| !scalar.is_whitespace()) {
            assert!(
                provider.map_char(scalar).is_some(),
                "game source {index} uses {scalar:?}, which the play font lacks"
            );
        }
    }
}

#[test]
fn plugins_register_every_font_role() {
    let mut samples = App::headless(32, 32);
    samples.add_plugin(PlayFontPlugin);
    let mut games = App::headless(32, 32);
    games.add_plugin(GameFontPlugin);

    let samples = samples.world.resource::<FontManager>().unwrap();
    let games = games.world.resource::<FontManager>().unwrap();
    for token in [FontToken::Default, FontToken::Heading, FontToken::Mono] {
        let font = samples.resolve(token.cache_key());
        assert_eq!(font.family, "MIRUI Play");
        assert_eq!(font.size, 12);
        let font = games.resolve(token.cache_key());
        assert_eq!(font.family, "Play Label");
        assert_eq!(font.size, GRID);
    }
    let backing = samples.resolve(FontToken::FALLBACK.cache_key());
    assert_eq!(backing.family, "MIRUI Play CJK");
    assert!(backing.map_char('光').is_some());
    let geist = samples.resolve(FontToken::Default.cache_key());
    assert!(geist.map_char('g').is_some() && geist.map_char('光').is_none());
}

#[test]
fn play_font_covers_declared_charset_and_small_sizes() {
    let provider =
        MirxFontProvider::from_mirx(PIXEL_FONT_BYTES, &mirx::reader::PayloadLimits::HOST).unwrap();
    for scalar in FONT_CHARSET
        .chars()
        .filter(|scalar| !scalar.is_whitespace())
    {
        assert!(provider.map_char(scalar).is_some(), "missing {scalar}");
    }
    for source in [TWIN_SOURCE, FOLD_SOURCE, PICTURE_SOURCE] {
        for scalar in source
            .chars()
            .filter(|scalar| !scalar.is_ascii() && !scalar.is_whitespace())
        {
            assert!(provider.map_char(scalar).is_some(), "missing {scalar}");
        }
    }
    let glyph = provider.map_char('光').unwrap();
    for size in [10, 20, 30] {
        let raster = provider.raster(glyph, size, size).unwrap();
        assert_eq!(
            raster.representation.kind(),
            FontRepresentationKind::Coverage { bits: 1 }
        );
        assert_eq!(raster.representation.design_ppem(), size);
    }
}

#[test]
fn compact_labels_draw_every_size_from_a_whole_strike() {
    let font = Font::from_mirx_with(
        "Play Label",
        GRID,
        PIXEL_FONT_BYTES,
        &mirx::reader::PayloadLimits::HOST,
    )
    .unwrap()
    .with_pixel_grid(GRID);
    let glyph = font.map_char('光').unwrap();
    for (asked, drawn) in [(7, 10), (9, 10), (13, 10), (18, 20), (34, 30)] {
        assert_eq!(font.ppem_for(Some(asked)), drawn);
        let raster = font.raster(glyph, asked).unwrap();
        assert_eq!(raster.representation.design_ppem(), drawn);
        assert_eq!(
            font.glyph_advance(glyph, asked),
            font.glyph_advance(glyph, drawn)
        );
    }
}

#[test]
fn game_title_strike_is_installed_and_covers_its_labels() {
    let mut app = App::headless(32, 32);
    app.add_plugin(GameFontPlugin);
    let fonts = app.world.resource::<FontManager>().unwrap();
    let face = fonts.resolve(TITLE_FACE.cache_key());
    assert_eq!(face.family, "Play Title");
    for c in include_str!("../../../../src/gallery/demos/assets/play/titles.txt")
        .trim_end()
        .chars()
    {
        assert!(face.map_char(c).is_some(), "missing {c}");
    }
}

#[cfg(feature = "std")]
#[test]
fn label_advances_and_baselines_are_stable_on_scaled_displays() {
    let limits = &mirx::reader::PayloadLimits::HOST;
    let small = Font::from_mirx_with("Base", GRID, PIXEL_FONT_BYTES, limits).unwrap();
    let labels = Font::from_mirx_with("Play Label", GRID, GAME_LABELS, limits).unwrap();
    let title = Font::from_mirx_with("Play Title", 14, GAME_TITLES, limits).unwrap();
    for ch in FONT_CHARSET.chars().filter(|c| !c.is_whitespace()) {
        let id = labels.map_char(ch).unwrap();
        assert_eq!(
            labels.glyph_advance(id, GRID),
            small.glyph_advance(small.map_char(ch).unwrap(), GRID),
            "{ch}"
        );
        for size in [10, 12, 14, 15, 20, 25, 30, 40] {
            labels
                .with_raster_for_output(id, GRID, size, |r| {
                    assert_eq!(r.representation.design_ppem(), size);
                    assert!(
                        r.region.is_some_and(|b| b.width() > 0 && b.height() > 0),
                        "{ch} at {size}"
                    );
                })
                .unwrap();
        }
    }
    for size in [14, 18, 21, 24, 28, 35, 42, 56] {
        title
            .with_raster_for_output(title.map_char('岛').unwrap(), 14, size, |r| {
                assert_eq!(r.representation.design_ppem(), size);
            })
            .unwrap();
    }
    assert_eq!(small.metrics(GRID).ascender, labels.metrics(GRID).ascender);
    assert_eq!(
        small.metrics(GRID).descender,
        labels.metrics(GRID).descender
    );
}
