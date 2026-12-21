use mirui::types::Fixed;
use mirui_continuum::math::{PI, TAU, abs, fx, fxi};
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
        assert!(spec.target_speed_mps > fxi(15));
    }
    let cut = sched.request_world(fxi(100), WorldId::City);
    assert!(cut > fxi(100));
    let mid = sched.blend_at(cut + sched.blend_len / 2, Fixed::ZERO);
    assert!(mid.is_transition());
    let after = sched.blend_at(cut + sched.blend_len + fxi(120), Fixed::ZERO);
    assert_eq!(after.dominant(), WorldId::City);
}

#[test]
fn road_alignment_clamps_grade_and_clears_liquid_surfaces() {
    let mut sched = WorldSchedule::new(7);
    sched.reset_at(Fixed::ZERO, WorldId::Heaven);
    let road = RoadNetwork::new(7, &sched);

    let mut samples = [RoadSample::default(); 64];
    let n = road.fill_profile_window(Fixed::ZERO, fxi(1200), &mut samples);
    assert_eq!(n, 64);

    let mut bridge_count = 0;
    for smp in &samples {
        assert!(
            abs(smp.grade) <= fx(11, 100),
            "grade {:?} exceeded highway limit at s={:?}",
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
    sched.reset_at(fxi(600), WorldId::UpsideDown);
    let blend = sched.blend_at(fxi(700), Fixed::ZERO);
    let start = blend.segment_start_s;
    let end = blend.segment_end_s;

    let r_entry_mid = corkscrew_roll_at(start + CORKSCREW_LEN_M / 2, &sched);
    assert!(
        abs(r_entry_mid - PI / 2) < fx(25, 100),
        "entry midpoint should be ~90 deg, got {:?}",
        r_entry_mid
    );

    let r_inside = corkscrew_roll_at(start + CORKSCREW_LEN_M + fxi(200), &sched);
    assert!(
        abs(r_inside - PI) < fx(5, 100),
        "inside upside-down should hold 180 deg, got {:?}",
        r_inside
    );

    let r_exit_mid = corkscrew_roll_at(end - CORKSCREW_LEN_M / 2, &sched);
    assert!(
        abs(r_exit_mid - (PI + PI / 2)) < fx(25, 100),
        "exit midpoint should be ~270 deg, got {:?}",
        r_exit_mid
    );
    assert!(r_exit_mid > PI && r_exit_mid < TAU);
}

#[test]
fn surveyor_pin_reroutes_highway_laterally() {
    let mut sim = ContinuumSim::new(17);
    let before = sim.road.sample_at(sim.car.s + fxi(420));

    sim.place_surveyor_pin(fxi(75), fxi(420), false);
    let after = sim.road.sample_at(sim.car.s + fxi(420));

    assert!(
        abs(after.x - before.x) > fxi(8),
        "surveyor pin should pull road alignment laterally (before={:?}, after={:?})",
        before.x,
        after.x
    );
}

#[test]
fn hover_rig_engages_above_40_kmh_and_disengages_below_20_kmh() {
    let mut rig = HoverRig::default();
    assert_eq!(rig.phase, HoverPhase::WheelsDown);

    for _ in 0..60 {
        rig.update(fxi(15), fx(1, 20));
    }
    assert_eq!(rig.phase, HoverPhase::Hovering);
    assert!(rig.fold > fx(99, 100));
    assert!(rig.wheel_fold_deg() > fxi(89));

    for _ in 0..20 {
        rig.update(fx(833, 100), fx(1, 20));
    }
    assert_eq!(rig.phase, HoverPhase::Hovering);

    for _ in 0..80 {
        rig.update(fxi(3), fx(1, 20));
    }
    assert_eq!(rig.phase, HoverPhase::WheelsDown);
    assert!(rig.fold < fx(1, 100));
}

#[test]
fn autopilot_crosses_requested_world_and_records_journal_entry() {
    let mut sim = ContinuumSim::new(23);
    sim.set_style(StyleId::Ink);
    sim.request_world(WorldId::Coast);

    for _ in 0..960 {
        sim.step(fx(1, 30), DriveInput::default());
    }
    assert_eq!(sim.current_blend().dominant(), WorldId::Coast);
    assert!(sim.journal.len() >= 2);

    let first = sim.journal.recent(sim.journal.len() - 1).unwrap();
    sim.jump_to_journal(first);
    assert_eq!(sim.current_blend().dominant(), first.world);
}

#[test]
fn traffic_drives_and_critter_knockup_launches_cleanly() {
    let mut sim = ContinuumSim::new(31);
    assert!(sim.traffic.iter().any(|t| t.active));
    assert!(sim.critters.iter().any(|c| c.active));

    // Place a woodland deer directly in front of the Stratos-GT and verify knock-up launch.
    sim.critters[0] = mirui_continuum::sim::Critter {
        active: true,
        kind: mirui_continuum::sim::CritterKind::Deer,
        s: sim.car.s,
        x: sim.car.x,
        y: sim.car.y,
        z: sim.car.z,
        vx: Fixed::ZERO,
        vy: Fixed::ZERO,
        vz: Fixed::ZERO,
        yaw: Fixed::ZERO,
        tumble: Fixed::ZERO,
        knocked: false,
        life_s: fxi(10),
        variant: 0,
    };
    sim.step(fx(1, 30), DriveInput::default());
    assert!(sim.critters[0].knocked, "deer should launch when struck");
    assert!(sim.critters[0].vy > fxi(4));
    assert!(sim.car.collision_shock > fx(3, 10));

    // Verify per-world sky pinning and loop toggling.
    assert_eq!(sim.schedule.world_sky_pin(WorldId::Alpine), None);
    sim.schedule.cycle_world_sky_pin(WorldId::Alpine);
    assert_eq!(
        sim.schedule.world_sky_pin(WorldId::Alpine),
        Some(mirui_continuum::SkyMood::Noon)
    );
    sim.schedule.cycle_world_sky_pin(WorldId::Alpine);
    assert_eq!(
        sim.schedule.sky_for(WorldId::Alpine),
        mirui_continuum::SkyMood::Golden
    );
    sim.schedule.toggle_world(WorldId::Desert);
    assert!(!sim.schedule.is_enabled(WorldId::Desert));
}
