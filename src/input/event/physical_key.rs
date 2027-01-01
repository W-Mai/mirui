macro_rules! declare {
    ($($key:ident, $sdl:ident, $linux:ident, $text:literal;)*) => {
        /// Keyboard positions, independent of the active text layout. Letter names describe US key positions, not committed characters.
        #[mirui::native]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum PhysicalKey { $($key,)* }

        impl PhysicalKey {
            pub(crate) const fn is_text_entry(self) -> bool {
                match self { $(Self::$key => $text,)* }
            }
        }

        crate::types::wire_mirror!(PhysicalKey = mirui_schema::key::PhysicalKey { $($key),* });
    };
}

mirui_schema::for_each_physical_key!(declare);
