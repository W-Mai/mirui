//! Widgets the VM builds from `ui!` match the native ones.

use crate::support;
use support::conformance::Dual;

/// A `Button` holds a label `Text` only when it is given text.
mod button_text {
    crate::dual_module!(module {
        #[model(export)]
        pub struct M {
            #[observe]
            pub n: i32,
        }

        #[model]
        impl M {
            pub fn new() -> Self {
                Self { n: 0 }
            }
            pub fn bump(&mut self) {
                self.n += 1;
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(M)) -> Entity {
            ui! {
                Column {
                    Button (id: "children") {
                        Text (id: "inner", "inside")
                    }
                    Button (id: "empty", width: 40, height: 20)
                    Button (id: "label", "label")
                    Button (id: "bounded", capacity: 8, text: $format!("{}", m.n()))
                    Button (id: "live", text: $format!("n={}", m.n()))
                    Button (id: "styled", paragraph: ParagraphStyle::label_start(), "start")
                    Button (id: "go", "go") on Tap { m.bump(); }
                }
            }
        }
    });

    #[test]
    fn matches_native() {
        let mut dual = super::Dual::new(module::SOURCE, "panel", (200, 300), |app, root| {
            let model = app.add_model(module::M::new()).finish();
            app.compose(root, module::panel(model));
        });
        dual.same("mounted");
        assert_eq!(dual.texts("children"), (None, None));
        assert_eq!(dual.texts("empty"), (None, None));
        dual.tap("go");
        dual.same("after a tap");
        assert_eq!(dual.same_text("bounded"), "1");
        assert_eq!(dual.same_text("live"), "n=1");
    }
}

/// `style:` preset transitions go to the preset layer, a widget's own to its
/// own layer.
mod transition_layers {
    use mirui::anim::{EntityTransitions, Transition};
    use mirui::ecs::World;
    use mirui::schema::anim::AnimSlot;

    crate::dual_module!(module {
        const CARD: StylePreset = style! {
            frame: (64, 40),
            animate: (bg_color = SNAPPY, border_radius = SNAPPY),
        };

        #[compose(export)]
        pub fn panel() -> Entity {
            ui! {
                Column {
                    View (id: "preset", style: CARD)
                    View (id: "own", style: CARD, animate: (border_radius = BOUNCY))
                }
            }
        }
    });

    type Layers = (
        Vec<(AnimSlot, Transition)>,
        Vec<(AnimSlot, Transition)>,
        Vec<(AnimSlot, Transition)>,
    );

    fn layers(world: &World, id: &str) -> Layers {
        let entity = world.find_by_id(id).expect("widget");
        let layers = world.get::<EntityTransitions>(entity).expect("transitions");
        (
            layers.ui_layer.to_vec(),
            layers.inline_layer.to_vec(),
            layers.class_layer.to_vec(),
        )
    }

    #[test]
    fn matches_native() {
        let dual = super::Dual::new(module::SOURCE, "panel", (200, 120), |app, root| {
            app.compose(root, module::panel());
        });
        dual.same_tree("mounted");
        for id in ["preset", "own"] {
            let native = layers(&dual.native.world, id);
            assert_eq!(native, layers(&dual.vm.world, id), "layers of `{id}`");
            assert!(
                native.0.len() < 2 && native.1.len() == 2,
                "{id}: {native:?}"
            );
        }
    }
}
