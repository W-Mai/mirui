//! Built-in vector icon names.

macro_rules! icon_table {
    ($($id:ident => ($const_name:literal, $short_name:literal)),+ $(,)?) => {
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum IconId {
            $($id),+
        }

        impl IconId {
            pub const ALL: &'static [Self] = &[$(Self::$id),+];

            /// Decode a wire discriminant into an [`IconId`].
            pub const fn from_u8(raw: u8) -> Option<Self> {
                if (raw as usize) < Self::ALL.len() {
                    Some(Self::ALL[raw as usize])
                } else {
                    None
                }
            }

            /// Name of the `mirui::ui::icons` constant.
            pub const fn const_name(self) -> &'static str {
                match self {
                    $(Self::$id => $const_name),+
                }
            }

            /// Name carried by the string form of the `Icon` path property.
            pub const fn short_name(self) -> &'static str {
                match self {
                    $(Self::$id => $short_name),+
                }
            }
        }

        const _: () = {
            let mut i = 0;
            while i < IconId::ALL.len() {
                assert!(IconId::ALL[i] as u8 == i as u8);
                i += 1;
            }
        };

        /// Invokes `$consumer!` with one `Variant => ("ICON_NAME", "short_name");`
        /// row per built-in icon, in `IconId` declaration order.
        #[macro_export]
        macro_rules! for_each_icon {
            ($consumer:ident) => {
                $consumer! {
                    $($id => ($const_name, $short_name);)+
                }
            };
        }
    };
}

icon_table! {
    Home => ("ICON_HOME", "home"),
    Check => ("ICON_CHECK", "check"),
    Cross => ("ICON_CROSS", "cross"),
    Plus => ("ICON_PLUS", "plus"),
    Minus => ("ICON_MINUS", "minus"),
    ArrowRight => ("ICON_ARROW_RIGHT", "arrow_right"),
    ArrowLeft => ("ICON_ARROW_LEFT", "arrow_left"),
    ArrowUp => ("ICON_ARROW_UP", "arrow_up"),
    ArrowDown => ("ICON_ARROW_DOWN", "arrow_down"),
    ChevronRight => ("ICON_CHEVRON_RIGHT", "chevron_right"),
    ChevronLeft => ("ICON_CHEVRON_LEFT", "chevron_left"),
    ChevronUp => ("ICON_CHEVRON_UP", "chevron_up"),
    ChevronDown => ("ICON_CHEVRON_DOWN", "chevron_down"),
    Star => ("ICON_STAR", "star"),
    Heart => ("ICON_HEART", "heart"),
    Play => ("ICON_PLAY", "play"),
    Pause => ("ICON_PAUSE", "pause"),
    Stop => ("ICON_STOP", "stop"),
    Circle => ("ICON_CIRCLE", "circle"),
    Square => ("ICON_SQUARE", "square"),
}

/// Resolves either a constant name or a short name.
pub fn icon_by_name(name: &str) -> Option<IconId> {
    IconId::ALL
        .iter()
        .copied()
        .find(|id| id.const_name() == name || id.short_name() == name)
}
