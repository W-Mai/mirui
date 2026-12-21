//! The sprite-stack native API: description contents and VM linking.

use mirui::api::{ApiCatalog, NativeApi, TyRef};
use mirui::types::Fixed;
use mirui_sprite_stack::SpriteStackApi;
use mirvm::Val;
use mirvm::native::{NativeCx, NativeImport, NativeRegistry};

#[test]
fn description_lists_widget_props_and_value_types() {
    let desc = SpriteStackApi::description();
    assert_eq!(desc.namespace, "mirui_sprite_stack");
    assert!(desc.is_sealed());
    let widget = &desc.widgets[0];
    assert_eq!(widget.name, "SpriteStack");
    let props: Vec<_> = widget.props.iter().map(|p| p.name).collect();
    assert_eq!(props, ["asset", "yaw", "pitch", "scale", "layer_spacing"]);
    let TyRef::Named(handle) = widget.props[0].ty else {
        panic!("asset prop type: {:?}", widget.props[0].ty);
    };
    assert_eq!((handle.namespace, handle.name), ("mirui", "Handle"));
    assert!(desc.find_type("Pose").is_some());
    assert!(desc.find_type("ProjectedPoint").is_some());
    assert!(desc.find_type("WorldRay").is_some());
    assert!(desc.find_type("CameraPoint").is_some());
    assert!(desc.find_type("Tint").is_none());
    assert!(desc.find_type("SpriteStackAsset").is_some());
    assert!(desc.find_type("FrameSize").is_some());
    assert!(desc.find_type("TerrainGrid").is_some());
    assert!(desc.find_type("StackVisual").is_some());
    assert!(desc.find_type("StackVisualInput").is_some());
    assert!(desc.find_type("Geometry").is_some());

    let viewport = desc
        .widgets
        .iter()
        .find(|w| w.name == "StackViewport")
        .expect("StackViewport widget");
    assert_eq!(
        viewport.default_style,
        mirui::__macro_support::DefaultStyle::Expand
    );
    let vp_props: Vec<_> = viewport.props.iter().map(|p| p.name).collect();
    assert_eq!(vp_props, ["stage", "camera", "resolution"]);

    let stage = desc
        .models
        .iter()
        .find(|m| m.name == "StackStage")
        .expect("StackStage model");
    assert!(stage.constructors.iter().any(|c| c.name == "bounded"));
    for method in ["len", "is_empty", "revision"] {
        assert!(
            stage.methods.iter().any(|m| m.name == method),
            "missing StackStage::{method}"
        );
    }

    let height_field = desc
        .models
        .iter()
        .find(|m| m.name == "HeightField")
        .expect("HeightField model");
    assert!(height_field.constructors.iter().any(|c| c.name == "empty"));
    for method in [
        "revision",
        "grid",
        "address_at",
        "color",
        "height_at",
        "set_cell",
        "fill_rect",
    ] {
        assert!(
            height_field.methods.iter().any(|m| m.name == method),
            "missing HeightField::{method}"
        );
    }

    for cmd in [
        "stage.attach",
        "stage.transfer",
        "stage.set_pose",
        "stage.set_visible",
    ] {
        assert!(
            desc.commands.iter().any(|c| c.name == cmd),
            "missing command {cmd}"
        );
    }
}

#[test]
fn widget_and_pose_link_and_run_through_thunks() {
    let mut registry = NativeRegistry::with_mirui();
    registry.register::<SpriteStackApi>().unwrap();
    let at = registry
        .find_method("mirui_sprite_stack", "Pose", "at")
        .unwrap();
    let dep = registry.dependency("mirui_sprite_stack").unwrap();
    let index = registry
        .link(
            &[dep],
            &[NativeImport {
                dependency: 0,
                local_id: at.id.unwrap(),
            }],
        )
        .unwrap()[0];
    let mut out = [Val::UNIT; 9];
    registry
        .call(
            index,
            &mut NativeCx::pure(),
            &[
                Val::fixed(Fixed::ONE),
                Val::fixed(Fixed::HALF),
                Val::fixed(Fixed::ZERO),
            ],
            &mut out,
        )
        .unwrap();
    assert_eq!(out[1].as_fixed().unwrap(), Fixed::HALF);
    assert_eq!(out[3].as_fixed().unwrap(), Fixed::ZERO, "yaw");
    assert_eq!(out[6].as_fixed().unwrap(), Fixed::ONE, "scale.x");
    assert_eq!(out[7].as_fixed().unwrap(), Fixed::ONE, "scale.y");
    assert_eq!(out[8].as_fixed().unwrap(), Fixed::ONE, "scale.z");
}
