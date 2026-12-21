use mirui::api::{Caps, FnDesc, ImplDesc, TypePath};

use super::*;

fn catalog() -> (Vec<&'static ApiDescription>, &'static str) {
    let d = mirui::api::Mirui::description();
    (vec![d], d.namespace)
}

fn method(c: &ConstCatalog<'_>, ns: &str, ty: &str, name: &str) -> (u16, CallableRef) {
    let e = c.find_method(ns, ty, name).expect("described");
    (e.id.expect("callable id"), e.item)
}

#[test]
fn runs_the_native_thunk() {
    let (apis, ns) = catalog();
    let c = ConstCatalog::new(&apis);
    let (id, item) = method(&c, ns, "Fixed", "from_f32");
    let Some(Ok(ConstNative::Raw(slots))) = c.const_call(ns, id, &item, &[ConstNative::Float(0.1)])
    else {
        panic!("no value");
    };
    assert_eq!(val(slots[0]).as_fixed().ok(), Some(Fixed::from_f32(0.1)));
    let (id, item) = method(&c, ns, "Fixed", "to_int");
    let value = c.const_call(ns, id, &item, &[ConstNative::Raw(slots)]);
    assert_eq!(value, Some(Ok(ConstNative::Int(0))));
}

static RET: TyRef = TyRef::I32;
static OWNER: ImplDesc = ImplDesc {
    self_ty: TyRef::Named(TypePath::new("t", "T")),
    trait_name: None,
    consts: &[],
    fns: &[],
};

fn reads_world(cx: &mut ConstCx, _: &[Val], _: &mut [Val]) -> Result<(), ConstTrap> {
    ConstAbi::world(cx).map(drop)
}

#[test]
fn callables_needing_the_app_fail_with_a_help() {
    static PURE: FnDesc = FnDesc {
        name: "count",
        receiver: Receiver::None,
        params: &[],
        ret: RET,
        caps: Caps::PURE,
        is_const: true,
        erased: &[],
    };
    static IO: FnDesc = FnDesc {
        caps: Caps::IO,
        ..PURE
    };
    let linked: [LinkedThunks; 1] = [("t", &[reads_world])];
    let c = ConstCatalog {
        apis: &[],
        index: ApiIndex::for_apis(&[]),
        linked: &linked,
    };
    for item in [&PURE, &IO] {
        let callable = CallableRef::Method {
            owner: &OWNER,
            item,
        };
        let Some(Err(message)) = c.const_call("t", 0, &callable, &[]) else {
            panic!("expected an error");
        };
        assert!(message.contains("needs the running app"), "{message}");
    }
}
