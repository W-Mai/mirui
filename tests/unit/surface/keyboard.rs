use crate::input::event::input::PhysicalKey;

macro_rules! check_round_trip {
    ($($key:ident, $sdl:ident, $linux:ident, $text:literal;)*) => {
        #[test]
        fn declared_positions_round_trip_without_allocating() {
            assert_eq!(
                crate::test_support::tracked_allocations(|| {
                    $(
                        assert_eq!(super::from_web(stringify!($key)), Some(PhysicalKey::$key));
                        #[cfg(feature = "sdl")]
                        assert_eq!(super::from_sdl(sdl2::keyboard::Scancode::$sdl), Some(PhysicalKey::$key));
                        #[cfg(any(feature = "wgpu", feature = "softbuffer"))]
                        assert_eq!(
                            super::from_winit(winit::keyboard::PhysicalKey::Code(
                                winit::keyboard::KeyCode::$key
                            )),
                            Some(PhysicalKey::$key)
                        );
                    )*
                    assert_eq!(super::from_web("Unidentified"), None);
                    assert_eq!(super::from_web("é"), None);
                }),
                0
            );
        }
    };
}

mirui_schema::for_each_physical_key!(check_round_trip);
