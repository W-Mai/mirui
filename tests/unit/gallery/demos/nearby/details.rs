use super::*;

#[test]
fn detail_reading_reverses_immediately_after_clamped_repeated_input() {
    let mut state = State {
        load: Load::Ready {
            document: Document::example(0, "Example".into(), "NES"),
        },
        ..Default::default()
    };
    state.prepare_geometry();
    state.viewport(100.into());
    for index in 0..5 {
        state.measure(index, 80.into());
    }
    state.expanded = true;
    let mut offset = state.offset(Section::Saves, 0, 5, Fixed::ZERO);
    state.scroll = 8192;
    offset = state.offset(Section::Saves, 0, 5, offset);
    assert_eq!(offset, 300);
    state.scroll = 8168;
    offset = state.offset(Section::Saves, 0, 5, offset);
    assert_eq!(offset, 276);
    assert_eq!(state.offset(Section::Saves, 0, 5, offset), offset);
}

#[test]
fn detail_reading_geometry_and_origin_changes_do_not_replay_consumed_input() {
    let mut state = State {
        load: Load::Ready {
            document: Document::example(0, "Example".into(), "NES"),
        },
        ..Default::default()
    };
    state.prepare_geometry();
    state.viewport(100.into());
    for index in 0..5 {
        state.measure(index, 80.into());
    }
    state.expanded = true;
    state.scroll = 8192;
    let mut offset = state.offset(Section::Saves, 0, 5, Fixed::ZERO);
    assert_eq!(offset, 300);
    state.viewport(200.into());
    offset = state.offset(Section::Saves, 0, 5, offset);
    assert_eq!(offset, 200);
    assert_eq!(state.offset(Section::Saves, 0, 5, offset), offset);
    state.scroll -= 24;
    offset = state.offset(Section::Saves, 0, 5, offset);
    assert_eq!(offset, 176);
    state.scroll = 0;
    offset = state.offset(Section::Core, 0, 3, offset);
    assert_eq!(offset, Fixed::ZERO);
    offset = state.offset(Section::Core, 1, 3, offset);
    assert_eq!(offset, 40);
    state.expanded = false;
    offset = state.offset(Section::Core, 0, 3, offset);
    assert_eq!(offset, Fixed::ZERO);
    assert_eq!(state.reading, None);
    state.expanded = true;
    assert_eq!(state.offset(Section::Core, 0, 3, offset), Fixed::ZERO);
    state.prepare_geometry();
    assert_eq!(state.reading, None);
    assert_eq!(state.last_scroll_input, 0);
}

#[test]
fn detail_measurements_reuse_prepared_storage_and_bound_focused_scrolling() {
    let mut state = State {
        load: Load::Ready {
            document: Document::example(0, "Example".into(), "NES"),
        },
        ..Default::default()
    };
    state.prepare_geometry();
    let rows = state.measures.as_ptr();
    let facts = state
        .measures
        .iter()
        .map(|measure| measure.facts.as_ptr())
        .collect::<Vec<_>>();
    state.viewport(100.into());
    for index in 0..5 {
        state.measure(index, 80.into());
        state.text_size(index, 0, 26.into());
        state.text_size(index, 1, 14.into());
    }
    assert_eq!(state.offset(Section::Saves, 4, 5, Fixed::ZERO), 300);
    state.expanded = true;
    state.scroll = 8192;
    assert_eq!(state.offset(Section::Saves, 4, 5, Fixed::ZERO), 300);
    for _ in 0..20 {
        for (index, row) in SAVES.iter().enumerate() {
            for field in 0..row.facts.len() {
                state.fact_measure(index, field, false, 14.into());
                state.fact_measure(index, field, true, 42.into());
            }
        }
        state.prepare_geometry();
    }
    assert_eq!(state.measures.as_ptr(), rows);
    assert_eq!(
        state
            .measures
            .iter()
            .map(|measure| measure.facts.as_ptr())
            .collect::<Vec<_>>(),
        facts
    );
}
