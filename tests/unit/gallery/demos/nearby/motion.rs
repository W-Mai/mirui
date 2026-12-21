use super::*;

#[test]
fn steady_timeline_samples_reuse_the_room_identity_storage() {
    let mut timeline = Timeline::default();
    let mut view = View {
        page: Page::Host,
        room_name: "Room".into(),
        ..View::default()
    };
    timeline.sample(&view, Some(0), 0, 0, copy::loading(&view.presentation()));
    let pointer = timeline.key.as_ref().unwrap().room.as_ptr();
    for at in 1..1000 {
        timeline.sample(&view, Some(0), at, 0, copy::loading(&view.presentation()));
        assert_eq!(timeline.key.as_ref().unwrap().room.as_ptr(), pointer);
    }
    view.phase = Phase::HostReady;
    timeline.sample(&view, Some(0), 1001, 0, copy::loading(&view.presentation()));
    assert_eq!(timeline.key.as_ref().unwrap().room.as_ptr(), pointer);
}

#[test]
fn card_projection_preserves_pixels_and_excludes_unrelated_activity() {
    for page in [Page::Games, Page::Choice, Page::Host, Page::Joined] {
        for age in 0..=SETTLED_MS {
            let frame = Frame {
                page,
                selected: Some(0),
                selection: age,
                phase_age: age / 2,
                press: age / 3,
                wave: Some(age),
                walking: true,
                ..Frame::default()
            };
            let cards = frame.cards();
            for index in [0, 1] {
                assert_eq!(cards.card_transform(index), frame.card_transform(index));
                assert_eq!(cards.card_color(index), frame.card_color(index));
            }
        }
    }
    let settled = Frame {
        selected: Some(0),
        ..Frame::default()
    };
    let loading = Frame {
        wave: Some(32),
        walking: true,
        ..settled
    };
    assert_eq!(settled.cards(), loading.cards());
    assert!(loading.wave.is_some());
}

#[test]
fn travel_retargets_continuously_and_finishes_inside_normalized_bounds() {
    let mut travel = Travel::default();
    travel.target(anchors::CHOICE_LEFT, 0, true);
    travel.target(anchors::CHOICE_RIGHT, 0, false);
    for now in 0..u64::from(timing::TRAVEL.duration_ms) {
        let current = travel.value(now);
        assert!((Fixed::ZERO..=Fixed::ONE).contains(&current));
        let next = if now % 2 == 0 {
            anchors::CHOICE_LEFT
        } else {
            anchors::CHOICE_RIGHT
        };
        travel.target(next, now, false);
        assert_eq!(travel.value(now), current);
    }
    let start = u64::from(timing::TRAVEL.duration_ms);
    travel.target(anchors::GUEST_HOME, start, false);
    // Repeated observations of the same target must not extend the movement.
    for now in start..=start + u64::from(timing::TRAVEL.duration_ms) {
        travel.target(anchors::GUEST_HOME, now, false);
    }
    assert_eq!(travel.value(start * 2), anchors::GUEST_HOME);
    assert!(!travel.moving(start * 2));
}

#[test]
fn entry_and_catalog_navigation_animate_without_poll_replays() {
    let mut timeline = Timeline::default();
    let mut view = View::default();
    for page in [Page::Mode, Page::Choice, Page::Mode, Page::Games] {
        view.page = page;
        assert_eq!(
            timeline
                .sample(&view, Some(0), 1000, 0, copy::loading(&view.presentation()))
                .selection,
            0
        );
        view.status = "Status update".into();
        assert_eq!(
            timeline
                .sample(&view, Some(0), 1120, 0, copy::loading(&view.presentation()))
                .selection,
            120
        );
        assert_eq!(
            timeline
                .sample(&view, Some(0), 2000, 0, copy::loading(&view.presentation()))
                .selection,
            SETTLED_MS
        );
    }
    view.core = "NES / FC".into();
    view.entries.push(super::super::data::GameRow {
        name: "Game".into(),
        ..Default::default()
    });
    assert_eq!(
        timeline
            .sample(&view, Some(0), 2100, 0, copy::loading(&view.presentation()))
            .selection,
        0
    );
    let moving = timeline.sample(&view, Some(0), 2160, 0, copy::loading(&view.presentation()));
    assert_ne!(moving.card_transform(0), Transform::IDENTITY);
    assert_eq!(moving.card_transform(1), Transform::IDENTITY);
    assert_eq!(
        timeline
            .sample(&view, Some(0), 3000, 0, copy::loading(&view.presentation()))
            .selection,
        SETTLED_MS
    );
}

#[test]
fn snapshots_do_not_replay_motion_and_bursts_cannot_accumulate_scale() {
    let mut timeline = Timeline::default();
    let view = View::default();
    timeline.sample(&view, Some(0), 0, 0, copy::loading(&view.presentation()));
    timeline.sample(&view, Some(1), 10, 0, copy::loading(&view.presentation()));
    assert_eq!(
        timeline
            .sample(&view, Some(1), 120, 0, copy::loading(&view.presentation()))
            .expansion(),
        (
            Fixed::from_f32(FOCUS_OUTSET_X_PERCENT),
            Fixed::from_f32(FOCUS_OUTSET_Y_PERCENT)
        )
    );
    for i in 0..100 {
        let frame = timeline.sample(
            &view,
            Some(i % 2),
            140 + i as u64 * 17,
            0,
            copy::loading(&view.presentation()),
        );
        let (x, y) = frame.expansion();
        assert!(
            (Fixed::ZERO..=Fixed::from_f32(FOCUS_OUTSET_X_PERCENT)).contains(&x)
                && (Fixed::ZERO..=Fixed::from_f32(FOCUS_OUTSET_Y_PERCENT)).contains(&y)
        );
    }
    let mut next = view.clone();
    next.status = "Updated status".into();
    let a = timeline.sample(&next, Some(1), 5000, 0, copy::loading(&next.presentation()));
    let b = timeline.sample(&next, Some(1), 6000, 0, copy::loading(&next.presentation()));
    assert_eq!(a, b);
    assert_eq!(b.expansion(), (Fixed::ZERO, Fixed::ZERO));
}

#[test]
fn readiness_and_reopening_follow_backend_state() {
    let mut timeline = Timeline::default();
    let mut view = View {
        page: Page::Host,
        phase: Phase::WaitingPeer,
        ..View::default()
    };
    timeline.sample(&view, None, 0, 0, copy::loading(&view.presentation()));
    view.phase = Phase::PeerPreparing;
    assert!(
        !timeline
            .sample(&view, None, 10, 0, copy::loading(&view.presentation()))
            .ready
    );
    view.phase = Phase::HostReady;
    view.ready = true;
    assert_eq!(
        timeline
            .sample(&view, Some(0), 20, 0, copy::loading(&view.presentation()))
            .phase_age,
        0
    );
    assert_eq!(
        Timeline::default()
            .sample(&view, Some(0), 20, 0, copy::loading(&view.presentation()))
            .phase_age,
        SETTLED_MS
    );
}

#[test]
fn session_routes_continue_from_current_positions_and_preserve_membership() {
    let mut timeline = Timeline::default();
    let mut view = View {
        page: Page::Host,
        phase: Phase::HostReady,
        ready: true,
        room_name: "Room".into(),
        ..View::default()
    };
    let ready = timeline.sample(&view, Some(0), 0, 0, copy::loading(&view.presentation()));
    view.phase = Phase::Starting;
    let start = timeline.sample(&view, Some(0), 10, 0, copy::loading(&view.presentation()));
    assert_eq!((ready.host, ready.guest), (start.host, start.guest));
    let moving = timeline.sample(&view, Some(0), 130, 0, copy::loading(&view.presentation()));
    assert!(moving.host > start.host && moving.guest > start.guest);
    view.page = Page::Leaving;
    view.phase = Phase::Leaving;
    view.room_name.clear();
    view.ready = false;
    let leaving = timeline.sample(&view, None, 130, 0, copy::loading(&view.presentation()));
    assert_eq!((moving.host, moving.guest), (leaving.host, leaving.guest));
    assert!(leaving.visitor);
    let settled = timeline.sample(&view, None, 1000, 0, copy::loading(&view.presentation()));
    assert!(settled.host < leaving.host && settled.guest < leaving.guest);
    assert!(!settled.host_walking && !settled.guest_walking);

    let mut alone = Timeline::default();
    view.page = Page::Host;
    view.phase = Phase::WaitingPeer;
    assert!(
        !alone
            .sample(&view, None, 0, 0, copy::loading(&view.presentation()))
            .visitor
    );
    view.page = Page::Leaving;
    view.phase = Phase::Leaving;
    assert!(
        !alone
            .sample(&view, None, 10, 0, copy::loading(&view.presentation()))
            .visitor
    );
}
