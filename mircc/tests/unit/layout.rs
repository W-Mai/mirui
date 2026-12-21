use super::*;
use miril::hir::DefId;
use miril::thir::{AdtDef, ExternTy, FieldDef, FloatTy, IntTy, VariantDef};
use mirui_schema::api::{Derives, FieldDesc, Shape, TypePath, VariantDesc};

fn field(name: &str, ty: Ty) -> FieldDef {
    FieldDef {
        name: name.into(),
        ty,
    }
}

fn variant(name: &str, fields: Vec<FieldDef>, discriminant: i128) -> VariantDef {
    VariantDef {
        name: name.into(),
        fields,
        discriminant,
    }
}

fn program() -> Program {
    let point = AdtDef {
        def: DefId(1),
        name: "Point".into(),
        kind: AdtKind::Struct,
        variants: vec![variant(
            "Point",
            vec![
                field("x", Ty::Int(IntTy::I32)),
                field("big", Ty::Int(IntTy::I64)),
                field("y", Ty::Float(FloatTy::F32)),
            ],
            0,
        )],
        is_model: false,
        is_dynamic_model: false,
        watches: Vec::new(),
        is_copy: true,
    };
    let shape = AdtDef {
        def: DefId(2),
        name: "Shape".into(),
        kind: AdtKind::Enum,
        variants: vec![
            variant("Empty", vec![], 0),
            variant("Circle", vec![field("r", Ty::Float(FloatTy::F64))], 1),
            variant(
                "Line",
                vec![field("a", Ty::Adt(DefId(1))), field("w", Ty::Bool)],
                2,
            ),
        ],
        is_model: false,
        is_dynamic_model: false,
        watches: Vec::new(),
        is_copy: true,
    };
    let unit = AdtDef {
        def: DefId(3),
        name: "Marker".into(),
        kind: AdtKind::Struct,
        variants: vec![variant("Marker", vec![], 0)],
        is_model: false,
        is_dynamic_model: false,
        watches: Vec::new(),
        is_copy: true,
    };
    Program {
        adts: vec![point, shape, unit],
        ..Program::default()
    }
}

#[test]
fn scalars() {
    let p = program();
    let one = [
        Ty::Bool,
        Ty::Char,
        Ty::Int(IntTy::I8),
        Ty::Int(IntTy::I16),
        Ty::Int(IntTy::I32),
        Ty::Int(IntTy::U8),
        Ty::Int(IntTy::U16),
        Ty::Int(IntTy::U32),
        Ty::Int(IntTy::Usize),
        Ty::Int(IntTy::Isize),
        Ty::Float(FloatTy::F32),
        Ty::String,
        Ty::reference(false, Ty::Str),
        Ty::reference(true, Ty::Int(IntTy::I64)),
        Ty::Vec(Box::new(Ty::Int(IntTy::I64))),
        Ty::FnPtr(vec![Ty::Int(IntTy::I64)], Box::new(Ty::Int(IntTy::I64))),
    ];
    for t in one {
        assert_eq!(slots(&p, &t), Ok(1), "{t}");
    }
    for t in [
        Ty::Int(IntTy::I64),
        Ty::Int(IntTy::U64),
        Ty::Float(FloatTy::F64),
        Ty::reference(false, Ty::Slice(Box::new(Ty::Int(IntTy::I64)))),
    ] {
        assert_eq!(slots(&p, &t), Ok(2), "{t}");
    }
    assert_eq!(slots(&p, &Ty::Unit), Ok(0));
    assert_eq!(slots(&p, &Ty::Never), Ok(0));
}

#[test]
fn unsized_and_error_types_fail() {
    let p = program();
    for t in [
        Ty::Str,
        Ty::Slice(Box::new(Ty::Bool)),
        Ty::Error,
        Ty::Infer(miril::thir::ty::TyVar(0)),
        Ty::Int(IntTy::I128),
        Ty::Adt(DefId(99)),
    ] {
        assert!(slots(&p, &t).is_err(), "{t}");
    }
}

#[test]
fn structs_tuples_arrays() {
    let p = program();
    let point = Ty::Adt(DefId(1));
    assert_eq!(slots(&p, &point), Ok(4));
    assert_eq!(field_offset(&p, &point, 0, 0), Ok(0));
    assert_eq!(field_offset(&p, &point, 0, 1), Ok(1));
    assert_eq!(field_offset(&p, &point, 0, 2), Ok(3));
    assert!(field_offset(&p, &point, 0, 3).is_err());
    assert_eq!(slots(&p, &Ty::Adt(DefId(3))), Ok(0));

    let tup = Ty::Tuple(vec![Ty::Bool, Ty::Int(IntTy::U64), point.clone()]);
    assert_eq!(slots(&p, &tup), Ok(7));
    assert_eq!(field_offset(&p, &tup, 0, 2), Ok(3));

    assert_eq!(slots(&p, &Ty::Array(Box::new(point.clone()), 3)), Ok(12));
    assert_eq!(
        slots(
            &p,
            &Ty::Array(Box::new(Ty::Array(Box::new(Ty::Int(IntTy::U8)), 4)), 2)
        ),
        Ok(8)
    );
    assert_eq!(slots(&p, &Ty::Array(Box::new(Ty::Bool), 0)), Ok(0));
    assert_eq!(
        slots(&p, &Ty::Range(Box::new(Ty::Int(IntTy::I64)), false)),
        Ok(4)
    );
    let range = Ty::Range(Box::new(Ty::Int(IntTy::I64)), true);
    assert_eq!(field_offset(&p, &range, 0, 1), Ok(2));
}

#[test]
fn enums() {
    let p = program();
    let l = Layout::new(&p);
    let shape = Ty::Adt(DefId(2));
    // tag + max(0, 2, 4 + 1)
    assert_eq!(l.slots(&shape), Ok(6));
    assert_eq!(l.field_offset(&shape, 1, 0), Ok(1));
    assert_eq!(l.field_offset(&shape, 2, 1), Ok(5));
    assert_eq!(l.payload_slots(&shape, 0), Ok(0));
    assert_eq!(l.payload_slots(&shape, 2), Ok(5));

    let opt = Ty::Option(Box::new(Ty::Int(IntTy::I64)));
    assert_eq!(l.slots(&opt), Ok(3));
    assert_eq!(l.field_offset(&opt, 1, 0), Ok(1));
    assert_eq!(l.slots(&Ty::Option(Box::new(opt.clone()))), Ok(4));
    let res = Ty::Result(Box::new(Ty::Bool), Box::new(Ty::Adt(DefId(1))));
    assert_eq!(l.slots(&res), Ok(5));
    assert_eq!(l.field_offset(&res, 0, 0), Ok(1));
    assert_eq!(l.field_offset(&res, 1, 0), Ok(1));
    assert_eq!(l.slots(&Ty::Option(Box::new(Ty::Unit))), Ok(1));
}

static VEC2_FIELDS: [FieldDesc; 2] = [
    FieldDesc {
        name: "x",
        ty: TyRef::F32,
    },
    FieldDesc {
        name: "y",
        ty: TyRef::I64,
    },
];
static VEC2: TypeDesc = TypeDesc {
    name: "Vec2",
    generics: &[],
    kind: TypeKind::Struct {
        shape: Shape::Named,
        fields: &VEC2_FIELDS,
    },
    derives: Derives::NONE,
};
static HANDLE: TypeDesc = TypeDesc {
    name: "Handle",
    generics: &[],
    kind: TypeKind::Opaque { slots: 3 },
    derives: Derives::NONE,
};
static NAMED_FIELD: [FieldDesc; 1] = [FieldDesc {
    name: "h",
    ty: TyRef::Named(TypePath::new("test", "Handle")),
}];
static EV_VARIANTS: [VariantDesc; 2] = [
    VariantDesc {
        name: "A",
        discriminant: 0,
        shape: Shape::Unit,
        fields: &[],
    },
    VariantDesc {
        name: "B",
        discriminant: 1,
        shape: Shape::Tuple,
        fields: &VEC2_FIELDS,
    },
];
static EV: TypeDesc = TypeDesc {
    name: "Ev",
    generics: &[],
    kind: TypeKind::Enum {
        variants: &EV_VARIANTS,
    },
    derives: Derives::NONE,
};
static WRAP: TypeDesc = TypeDesc {
    name: "Wrap",
    generics: &[],
    kind: TypeKind::Struct {
        shape: Shape::Named,
        fields: &NAMED_FIELD,
    },
    derives: Derives::NONE,
};

#[test]
fn extern_types() {
    let p = program();
    let ext = |desc: &'static TypeDesc| {
        Ty::Extern(ExternTy {
            namespace: "test",
            desc,
            arg: None,
        })
    };
    assert_eq!(slots(&p, &ext(&VEC2)), Ok(3));
    assert_eq!(slots(&p, &ext(&HANDLE)), Ok(3));
    assert_eq!(slots(&p, &ext(&EV)), Ok(4));
    // A named field needs the catalog.
    assert!(slots(&p, &ext(&WRAP)).is_err());

    let l = Layout::new(&p);
    assert_eq!(l.tyref_slots(&TyRef::Option(&TyRef::U64)), Ok(3));
    assert_eq!(l.tyref_slots(&TyRef::Ref(&TyRef::Slice(&TyRef::U8))), Ok(2));
    assert_eq!(l.tyref_slots(&TyRef::BoundedVec(&TyRef::I64, 4)), Ok(9));
    assert_eq!(
        l.tyref_slots(&TyRef::Result(
            &TyRef::Unit,
            &TyRef::Tuple(&[TyRef::Bool, TyRef::F64])
        )),
        Ok(4)
    );
}
