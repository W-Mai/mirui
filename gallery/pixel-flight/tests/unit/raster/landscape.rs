use super::*;
use crate::{flight::Settings, raster::PlacedAircraft};

#[test]
fn terrain_frame_preparation_keeps_every_active_shadow_caster() {
    let world = World::with_size(7, Fixed::from_ratio(33, 100), 64, 32, 16);
    let mut flight = Flight::new(&world, Settings::default());
    flight.set_wingmen(2);
    flight.jets[2].position = [
        Fixed::from_int(2000),
        Fixed::from_int(-2000),
        Fixed::from_int(77),
    ];
    let palette = Palette::new(Daylight::Sunset);
    let projection = flight.projection(128, 128);
    for elevation in [0, -82, 137] {
        let prepared = PreparedTerrain::new(
            world.at(Some(mirui_sprite_stack::Pose::at(0, elevation, 0))),
            &flight,
            &projection,
            &palette,
            &PlacedAircraft::from_flight(&flight),
        );
        for (index, jet) in flight.jets[..flight.count].iter().enumerate() {
            for axis in 0..2 {
                let base = projection.position[axis]
                    .rem_euclid(Fixed::from_int(world.period() as i32))
                    + Fixed::from_int(world.period() as i32) * Fixed::from_int(2);
                assert_eq!(
                    prepared.shadows[index].center[axis],
                    base + jet.position[axis] - projection.position[axis]
                        + palette.sun[axis] * jet.position[2]
                );
                for h in elevation..=elevation + world::MAX_HEIGHT as i32 {
                    let center = prepared.shadows[index].center[axis] - palette.sun[axis] * h;
                    assert!(
                        Fixed::from_int(prepared.shadow_bounds[axis]) <= center - prepared.reach
                    );
                    assert!(
                        Fixed::from_int(prepared.shadow_bounds[axis + 2])
                            >= center + prepared.reach
                    );
                }
            }
        }
    }
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            let _ = PreparedTerrain::new(
                world.at(Some(Default::default())),
                &flight,
                &projection,
                &palette,
                &PlacedAircraft::from_flight(&flight),
            );
        }),
        0
    );
    assert!(core::mem::size_of::<PreparedTerrain>() <= 120);
    let mut placed = PlacedAircraft::from_flight(&flight);
    placed[1] = None;
    let previous = placed[2].unwrap();
    let yaw = Fixed::from_ratio(1, 3);
    let roll = Fixed::from_ratio(1, 5);
    placed[2] = Some(PlacedAircraft::new(
        previous.position,
        [yaw, Fixed::ZERO, roll],
    ));
    let (sin, cos) = yaw.sin_cos();
    let bank = roll - flight.jets[2].spin();
    let span = bank.cos().abs().max(Fixed::from_ratio(3, 10)) * flight.settings.jet_scale;
    let prepared = PreparedTerrain::new(
        world.at(Some(Default::default())),
        &flight,
        &projection,
        &palette,
        &placed,
    );
    assert_eq!(prepared.shadow_count, 2);
    let shadow = prepared.shadows[1];
    assert_eq!((shadow.sin, shadow.cos, shadow.span), (sin, cos, span));
}

// Sweep the camera while keeping a landmark at a fixed world bearing.
// Reproject its *direction*, so world travel does not add parallax.
#[test]
fn distant_clouds_and_stars_stay_above_their_own_compass_bearing() {
    for focal in [17, 94, 141, 288] {
        let focal = Fixed::from_int(focal);
        for azimuth in [-804, -313, 0, 201, 608] {
            let angle = Fixed::from_bits(azimuth);
            let [u, v] = Panorama::new(angle, focal).sample(Fixed::ZERO, focal / 4);
            for step in -14..=14 {
                let delta = Fixed::from_ratio(step, 16);
                let (s, c) = delta.sin_cos();
                let panorama = Panorama::new(angle + delta, focal);
                let [x, y] = panorama.sample(focal * s / c, focal / 4 / c);
                let shift = ((x - u).round().to_int() + 512).rem_euclid(1024) - 512;
                assert!(shift.abs() <= 2, "focal {focal:?}, {step}: {u:?} -> {x:?}");
                assert!((v - y).abs() <= Fixed::ONE);
            }
        }
    }
}

#[test]
fn sky_wraps_at_a_full_turn_and_survives_a_change_of_focal_length() {
    let palette = Palette::new(Daylight::Day);
    for step in [-3167, -26, 0, 1, 27, 804, 1608] {
        let angle = Fixed::from_bits(step);
        let f = Fixed::from_int(96);
        let a = Panorama::new(angle, f);
        let b = Panorama::new(angle + crate::math::TAU, f);
        let zoom = Panorama::new(angle, f * 2);
        for x in -150..=150 {
            let offset = Fixed::from_int(x);
            let sample = a.sample(offset, f / 3);
            assert_eq!(sample, b.sample(offset, f / 3));
            let u = sample[0].round().to_int();
            let v = sample[1].round().to_int();
            assert_eq!(
                cloud_sample(&palette, u, v),
                cloud_sample(&palette, u + 1024, v)
            );
            assert_eq!(
                a.starlight(sample),
                a.starlight([sample[0] + Fixed::from_int(1024), sample[1]])
            );
            assert_eq!(sample, zoom.sample(offset * 2, f * 2 / 3));
        }
    }
}
