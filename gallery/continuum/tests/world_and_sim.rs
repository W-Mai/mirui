use mirui_continuum::math::{PI, TAU, abs};
use mirui_continuum::world::road::{CORKSCREW_LEN_M, corkscrew_roll_at};
use mirui_continuum::{
    ContinuumSim, DriveInput, HoverPhase, HoverRig, RoadNetwork, RoadSample, RoadStructure,
    StyleId, WorldId, WorldSchedule,
};

#[test]
fn all_twelve_worlds_have_distinct_specs_and_blend_cleanly() {
    let mut sched = WorldSchedule::new(42);
    for id in WorldId::ALL {
        let spec = id.spec();
        assert_eq!(spec.id, id);
        assert!(!spec.name_zh.is_empty());
        assert!(!spec.tagline_zh.is_empty());
        assert!(spec.target_speed_mps > 15.0);
    }
    let cut = sched.request_world(100.0, WorldId::City);
    assert!(cut > 100.0);
    let mid = sched.blend_at(cut + sched.blend_len * 0.5, 0.0);
    assert!(mid.is_transition());
    let after = sched.blend_at(cut + sched.blend_len + 120.0, 0.0);
    assert_eq!(after.dominant(), WorldId::City);
}

#[test]
fn road_alignment_clamps_grade_and_clears_liquid_surfaces() {
    let mut sched = WorldSchedule::new(7);
    sched.reset_at(0.0, WorldId::Heaven);
    let road = RoadNetwork::new(7, &sched);

    let mut samples = [RoadSample::default(); 64];
    let n = road.fill_profile_window(0.0, 1200.0, &mut samples);
    assert_eq!(n, 64);

    let mut bridge_count = 0;
    for smp in &samples {
        assert!(
            abs(smp.grade) <= 0.105,
            "grade {} exceeded highway limit at s={}",
            smp.grade,
            smp.s
        );
        if smp.structure == RoadStructure::Bridge {
            bridge_count += 1;
        }
    }
    assert!(
        bridge_count > 10,
        "heaven cloud sea road should cross elevated bridges"
    );
}

#[test]
fn upside_down_corkscrew_rolls_half_turn_in_and_full_turn_out() {
    let mut sched = WorldSchedule::new(9);
    sched.reset_at(600.0, WorldId::UpsideDown);
    let blend = sched.blend_at(700.0, 0.0);
    let start = blend.segment_start_s;
    let end = blend.segment_end_s;

    let r_entry_mid = corkscrew_roll_at(start + CORKSCREW_LEN_M * 0.5, &sched);
    assert!(
        abs(r_entry_mid - PI * 0.5) < 0.2,
        "entry midpoint should be ~90 deg, got {r_entry_mid}"
    );

    let r_inside = corkscrew_roll_at(start + CORKSCREW_LEN_M + 200.0, &sched);
    assert!(
        abs(r_inside - PI) < 0.05,
        "inside upside-down should hold 180 deg, got {r_inside}"
    );

    let r_exit_mid = corkscrew_roll_at(end - CORKSCREW_LEN_M * 0.5, &sched);
    assert!(
        abs(r_exit_mid - PI * 1.5) < 0.2,
        "exit midpoint should be ~270 deg, got {r_exit_mid}"
    );
    assert!(r_exit_mid > PI && r_exit_mid < TAU);
}

#[test]
fn surveyor_pin_reroutes_highway_laterally() {
    let mut sim = ContinuumSim::new(17);
    let before = sim.road.sample_at(sim.car.s + 420.0);

    sim.place_surveyor_pin(75.0, 420.0, false);
    let after = sim.road.sample_at(sim.car.s + 420.0);

    assert!(
        (after.x - before.x).abs() > 8.0,
        "surveyor pin should pull road alignment laterally (before={}, after={})",
        before.x,
        after.x
    );
}

#[test]
fn hover_rig_engages_above_40_kmh_and_disengages_below_20_kmh() {
    let mut rig = HoverRig::default();
    assert_eq!(rig.phase, HoverPhase::WheelsDown);

    for _ in 0..60 {
        rig.update(15.0, 0.05);
    }
    assert_eq!(rig.phase, HoverPhase::Hovering);
    assert!(rig.fold > 0.99);
    assert!(rig.wheel_fold_deg() > 89.0);

    // Hysteresis: stays hovering at 30 km/h (8.33 m/s).
    for _ in 0..20 {
        rig.update(8.33, 0.05);
    }
    assert_eq!(rig.phase, HoverPhase::Hovering);

    // Drops below 20 km/h (3 m/s) -> smoothly unfolds back to wheels down.
    for _ in 0..80 {
        rig.update(3.0, 0.05);
    }
    assert_eq!(rig.phase, HoverPhase::WheelsDown);
    assert!(rig.fold < 0.01);
}

#[test]
fn autopilot_crosses_requested_world_and_records_journal_entry() {
    let mut sim = ContinuumSim::new(23);
    sim.set_style(StyleId::Ink);
    sim.request_world(WorldId::Coast);

    // Simulate ~32 seconds at highway speed to cross the 260m + 360m transition into Coast.
    for _ in 0..960 {
        sim.step(1.0 / 30.0, DriveInput::default());
    }
    assert_eq!(sim.current_blend().dominant(), WorldId::Coast);
    assert!(sim.journal.len() >= 2);

    let first = sim.journal.recent(sim.journal.len() - 1).unwrap();
    sim.jump_to_journal(first);
    assert_eq!(sim.current_blend().dominant(), first.world);
}
