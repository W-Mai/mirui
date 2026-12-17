//! Compare immediate mounted state against business values, before any frame.
use mircc::Compiler;
use mirui::core::reactive::flush_signal_dirty;
use mirui::prelude::*;
use mirui::ui::widgets::{Slider, TabBar};
use mirvm::{Module, ModulePackage, VmRuntime, runtime::MirvmAppExt};

#[test]
fn mounted_properties_commit_together_and_preserve_unchanged_targets() {
    let mut children = String::new();
    let fields = [
        "value: $ if m.phase() == 1 {35} else {15}",
        "min: $ if m.phase() == 1 {30} else {10}",
        "max: $ if m.phase() == 1 {40} else {20}",
    ];
    for (idx, [i, j, k]) in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ]
    .into_iter()
    .enumerate()
    {
        children += &format!(
            "Slider(id: \"s{idx}\", {}, {}, {})\n",
            fields[i], fields[j], fields[k]
        );
    }
    let code = r#"
    use mirui::prelude::*;
    #[model] pub struct Mode {
        #[observe] pub phase: i32,
        #[observe] pub request: i32,
    }
    #[model] impl Mode {
        pub fn new() -> Self { Self {phase: 0, request: 80} }
        pub fn advance(&mut self) { self.phase += 1; }
    }
    #[compose(export)]
    pub fn panel(m: model!(Mode)) {
        ui! {
            Column() {
                @children
                TabBar(id:"a",selected:$ if m.phase()==1{6u8}else{2u8},count:$ if m.phase()==1{7u8}else{4u8})
                TabBar(id:"b",count:$ if m.phase()==1{7u8}else{4u8},selected:$ if m.phase()==1{6u8}else{2u8})
                Slider(id:"saved",value:$ m.request(),max:$ if m.phase()==1{50}else{100})
                Slider(id:"initial",value:80,max:$ if m.phase()==1{50}else{100})
                Slider(id:"beyond",value:140,max:$ if m.phase()==1{120}else{150})
                TabBar(id:"static",selected:5u8,count:$ if m.phase()==1{2u8}else{6u8})
            }
        }
    }
    "#.replace("@children",&children);
    let output = Compiler::new().compile_str(&code).unwrap();
    let bytes = ModulePackage::new(output.mrvm_bytes).encode_mirx().unwrap();
    let module = Module::from_mirx(bytes).unwrap();
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let mid = app.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut app.world, root, mid, "panel", &[]).unwrap();
    let slot = app.module_model_slot(mid, "Mode").unwrap();
    for (i, expected) in [15, 35, 15].into_iter().enumerate() {
        if i != 0 {
            app.call_model_method(mid, slot, "advance", &[]).unwrap();
            flush_signal_dirty(&mut app.world);
        }
        let read = |id: &str| {
            app.world
                .get::<Slider>(app.find_by_id(id).unwrap())
                .unwrap()
                .value
                .to_int()
        };
        for idx in 0..6 {
            assert_eq!(
                read(&format!("s{idx}")),
                expected,
                "order {idx}, update {i}"
            );
        }
        for id in ["a", "b"] {
            let tabs = app
                .world
                .get::<TabBar>(app.find_by_id(id).unwrap())
                .unwrap();
            assert_eq!((tabs.count, tabs.selected), [(4, 2), (7, 6), (4, 2)][i]);
        }
        assert_eq!(read("saved"), [80, 50, 80][i]);
        assert_eq!(read("initial"), [80, 50, 50][i]);
        assert_eq!(read("beyond"), [140, 120, 120][i]);
        let tabs = app
            .world
            .get::<TabBar>(app.find_by_id("static").unwrap())
            .unwrap();
        assert_eq!(tabs.selected, [5, 1, 1][i]);
    }
}
