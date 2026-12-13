use miril::hir::DefId;
use miril::thir::*;
use mirvm::format::{ModuleBuilder, VerifyLimits, verify_module};

use super::*;

fn ex(kind: ExprKind, ty: Ty) -> Expr {
    Expr {
        kind,
        ty,
        span: Default::default(),
    }
}

fn b(e: Expr) -> Box<Expr> {
    Box::new(e)
}

const I32: Ty = Ty::Int(IntTy::I32);
const I64: Ty = Ty::Int(IntTy::I64);
const U8: Ty = Ty::Int(IntTy::U8);
const USIZE: Ty = Ty::Int(IntTy::Usize);

fn local(id: u32, ty: Ty) -> Expr {
    ex(ExprKind::Local(LocalId(id)), ty)
}

fn int(v: i128, ty: Ty) -> Expr {
    ex(ExprKind::Lit(Lit::Int(v)), ty)
}

fn bin(op: BinOp, a: Expr, c: Expr) -> Expr {
    let ty = if op.is_comparison() {
        Ty::Bool
    } else {
        a.ty.clone()
    };
    ex(ExprKind::Binary(op, b(a), b(c)), ty)
}

fn block(stmts: Vec<Stmt>, tail: Option<Expr>, ty: Ty) -> Expr {
    ex(
        ExprKind::Block(Block {
            stmts,
            tail: tail.map(Box::new),
        }),
        ty,
    )
}

fn pat(kind: PatKind, ty: Ty) -> Pat {
    Pat {
        kind,
        ty,
        span: Default::default(),
    }
}

fn bind(id: u32, ty: Ty) -> Pat {
    pat(
        PatKind::Binding {
            local: LocalId(id),
            by_ref: None,
            sub: None,
        },
        ty,
    )
}

fn let_(id: u32, ty: Ty, init: Expr) -> Stmt {
    Stmt::Let {
        pat: bind(id, ty),
        init: Some(init),
        otherwise: None,
    }
}

/// A function whose first `params` locals are its parameters.
fn func(name: &str, locals: Vec<Ty>, params: usize, ret: Ty, value: Expr) -> FnDef {
    FnDef {
        def: DefId(1000),
        self_ty: None,
        prelude: false,
        name: name.into(),
        params: locals[..params].to_vec(),
        ret,
        body: Body {
            params: (0..params as u32).map(LocalId).collect(),
            locals: locals
                .into_iter()
                .enumerate()
                .map(|(i, ty)| LocalDecl {
                    name: format!("l{i}"),
                    ty,
                    mutable: true,
                    span: Default::default(),
                })
                .collect(),
            value,
        },
        is_const: false,
        model: None,
        public: true,
        system: false,
        compose: false,
    }
}

fn program(fns: Vec<FnDef>) -> Program {
    Program {
        adts: vec![point_adt(), shape_adt()],
        fns,
        consts: Vec::new(),
        views: Vec::new(),
    }
}

fn point_adt() -> AdtDef {
    AdtDef {
        def: DefId(1),
        name: "Point".into(),
        kind: AdtKind::Struct,
        variants: vec![VariantDef {
            name: "Point".into(),
            fields: vec![
                FieldDef {
                    name: "x".into(),
                    ty: I32,
                },
                FieldDef {
                    name: "y".into(),
                    ty: I64,
                },
            ],
            discriminant: 0,
        }],
        is_model: false,
        is_dynamic_model: false,
        watches: Vec::new(),
        is_copy: true,
    }
}

fn shape_adt() -> AdtDef {
    AdtDef {
        def: DefId(2),
        name: "Shape".into(),
        kind: AdtKind::Enum,
        variants: vec![
            VariantDef {
                name: "Empty".into(),
                fields: vec![],
                discriminant: 0,
            },
            VariantDef {
                name: "Circle".into(),
                fields: vec![FieldDef {
                    name: "0".into(),
                    ty: I32,
                }],
                discriminant: 1,
            },
            VariantDef {
                name: "Rect".into(),
                fields: vec![
                    FieldDef {
                        name: "0".into(),
                        ty: I32,
                    },
                    FieldDef {
                        name: "1".into(),
                        ty: I32,
                    },
                ],
                discriminant: 7,
            },
        ],
        is_model: false,
        is_dynamic_model: false,
        watches: Vec::new(),
        is_copy: true,
    }
}

const POINT: Ty = Ty::Adt(DefId(1));
const SHAPE: Ty = Ty::Adt(DefId(2));

/// Generate, register in a module builder, and run the MRVM verifier.
fn gen_verified(p: &Program) -> CodegenModule {
    let m = generate(p).unwrap_or_else(|e| panic!("codegen failed: {e:?}"));
    let mut builder = ModuleBuilder::new();
    m.emit_into(&mut builder, 0).expect("emit");
    let bytes = builder.encode();
    if let Err(e) = verify_module(&bytes, &VerifyLimits::default()) {
        panic!("verifier rejected module: {e:?}\n{}", m.disassemble());
    }
    m
}

fn listing(m: &CodegenModule, name: &str) -> Vec<String> {
    let f = m.function(name).unwrap_or_else(|| panic!("no fn {name}"));
    m.disassemble_fn(f)
        .lines()
        .skip(1)
        .map(|l| l.trim()[5..].to_string())
        .collect()
}

#[test]
fn i32_add() {
    let body = bin(BinOp::Add, local(0, I32), local(1, I32));
    let m = gen_verified(&program(vec![func("add", vec![I32, I32], 2, I32, body)]));
    let f = m.function("add").unwrap();
    assert_eq!(
        (f.param_slots, f.ret_slots, f.local_slots, f.max_stack),
        (2, 1, 2, 2)
    );
    assert_eq!(f.flags, SCOPED_STRINGS);
    assert_eq!(
        listing(&m, "add"),
        ["LoadLocal @0", "LoadLocal @1", "Arith add i32", "Ret"]
    );
}

#[test]
fn u8_and_i64_arithmetic() {
    let u8_body = bin(BinOp::Add, local(0, U8), int(200, U8));
    let i64_body = bin(BinOp::Mul, local(0, I64), int(1 << 40, I64));
    let shift = bin(BinOp::Shl, local(0, I64), local(1, I64));
    let m = gen_verified(&program(vec![
        func("u8", vec![U8], 1, U8, u8_body),
        func("i64", vec![I64], 1, I64, i64_body),
        func("shl", vec![I64, I64], 2, I64, shift),
    ]));
    assert_eq!(
        listing(&m, "u8"),
        ["LoadLocal @0", "PushConst u32 200", "Arith add u8", "Ret"]
    );
    assert_eq!(
        listing(&m, "i64"),
        ["LoadSlots 2 @0", "ConstLoad 2 @0", "Arith mul i64", "Ret"]
    );
    assert_eq!(m.const_data, [ConstSlot::Word(0), ConstSlot::Word(1 << 8)]);
    let f = m.function("i64").unwrap();
    assert_eq!((f.param_slots, f.ret_slots, f.max_stack), (2, 2, 4));
    assert_eq!(
        listing(&m, "shl"),
        [
            "LoadSlots 2 @0",
            "LoadSlots 2 @2",
            "Cast i64 -> u32",
            "Arith shl i64",
            "Ret"
        ]
    );
}

#[test]
fn casts_and_compare() {
    // (a as i64) < 3
    let cast = ex(ExprKind::Cast(b(local(0, U8))), I64);
    let body = bin(BinOp::Lt, cast, int(3, I64));
    let m = gen_verified(&program(vec![func("f", vec![U8], 1, Ty::Bool, body)]));
    let l = listing(&m, "f");
    assert_eq!(&l[..2], ["LoadLocal @0", "Cast u8 -> i64"]);
    assert!(l.contains(&"Cmp lt i64".to_string()), "{l:?}");
}

#[test]
fn struct_fields() {
    // fn get(p: Point) -> i64 { p.y }
    let get = func(
        "get",
        vec![POINT],
        1,
        I64,
        ex(ExprKind::Field(b(local(0, POINT)), 1), I64),
    );
    // fn set(p: Point) -> Point { p.x = 5; p }
    let assign = ex(
        ExprKind::Assign(
            b(ex(ExprKind::Field(b(local(0, POINT)), 0), I32)),
            b(int(5, I32)),
        ),
        Ty::Unit,
    );
    let set = func(
        "set",
        vec![POINT],
        1,
        POINT,
        block(vec![Stmt::Expr(assign)], Some(local(0, POINT)), POINT),
    );
    // fn make() -> Point { Point { x: 1, y: 2 } }
    let make = func(
        "make",
        vec![],
        0,
        POINT,
        ex(
            ExprKind::Adt {
                ty: POINT,
                variant: 0,
                fields: vec![int(1, I32), int(2, I64)],
            },
            POINT,
        ),
    );
    let m = gen_verified(&program(vec![get, set, make]));
    assert_eq!(listing(&m, "get"), ["LoadSlots 2 @1", "Ret"]);
    assert_eq!(
        listing(&m, "set"),
        ["PushSmallI32 5", "StoreLocal @0", "LoadSlots 3 @0", "Ret"]
    );
    assert_eq!(
        listing(&m, "make"),
        ["PushSmallI32 1", "ConstLoad 2 @0", "Ret"]
    );
    assert_eq!(m.function("set").unwrap().param_slots, 3);
}

#[test]
fn field_through_reference() {
    // fn bump(p: &mut Point) { p.x += 1 }
    let rty = Ty::reference(true, POINT);
    let deref = ex(ExprKind::Deref(b(local(0, rty.clone()))), POINT);
    let field = ex(ExprKind::Field(b(deref), 0), I32);
    let body = ex(
        ExprKind::AssignOp(BinOp::Add, b(field), b(int(1, I32))),
        Ty::Unit,
    );
    let m = gen_verified(&program(vec![func("bump", vec![rty], 1, Ty::Unit, body)]));
    assert_eq!(
        listing(&m, "bump"),
        [
            "LoadLocal @0",
            "Dup",
            "RefLoad 1 @0",
            "PushSmallI32 1",
            "Arith add i32",
            "RefStore 1 @0",
            "Ret"
        ]
    );
}

fn shape_match_fn() -> FnDef {
    // fn area(s: Shape) -> i32 { match s { Circle(r) => r, Rect(w, h) if w > 0 => w * h, _ => 0 } }
    let arms = vec![
        Arm {
            pat: pat(
                PatKind::Adt {
                    variant: 1,
                    fields: vec![(0, bind(1, I32))],
                },
                SHAPE,
            ),
            guard: None,
            body: local(1, I32),
        },
        Arm {
            pat: pat(
                PatKind::Adt {
                    variant: 2,
                    fields: vec![(0, bind(2, I32)), (1, bind(3, I32))],
                },
                SHAPE,
            ),
            guard: Some(bin(BinOp::Gt, local(2, I32), int(0, I32))),
            body: bin(BinOp::Mul, local(2, I32), local(3, I32)),
        },
        Arm {
            pat: pat(PatKind::Wild, SHAPE),
            guard: None,
            body: int(0, I32),
        },
    ];
    func(
        "area",
        vec![SHAPE, I32, I32, I32],
        1,
        I32,
        ex(
            ExprKind::Match {
                scrutinee: b(local(0, SHAPE)),
                arms,
            },
            I32,
        ),
    )
}

#[test]
fn enum_match() {
    let m = gen_verified(&program(vec![shape_match_fn()]));
    let f = m.function("area").unwrap();
    assert_eq!(f.param_slots, 3);
    assert_eq!(f.local_slots, 6);
    let l = listing(&m, "area");
    assert_eq!(
        &l[..6],
        [
            "LoadLocal @0",
            "PushConst u32 1",
            "Cmp eq u32",
            "JumpIfFalse 6",
            "LoadLocal @1",
            "Jump 23",
        ]
    );
    // Rect fields at offsets 1 and 2, guard, wildcard arm, no trap (exhaustive).
    assert!(l.contains(&"LoadLocal @2".to_string()));
    assert!(l.contains(&"Cmp gt i32".to_string()));
    assert!(!l.iter().any(|x| x.starts_with("Trap")), "{l:?}");
}

#[test]
fn enum_construct_and_cast() {
    // Shape::Circle(4) and (Shape::Rect discriminant table)
    let circle = ex(
        ExprKind::Adt {
            ty: SHAPE,
            variant: 1,
            fields: vec![int(4, I32)],
        },
        SHAPE,
    );
    let make = func("make", vec![], 0, SHAPE, circle);
    let cast = func(
        "disc",
        vec![SHAPE],
        1,
        I32,
        ex(ExprKind::Cast(b(local(0, SHAPE))), I32),
    );
    let m = gen_verified(&program(vec![make, cast]));
    assert_eq!(
        listing(&m, "make"),
        ["PushConst u32 1", "PushSmallI32 4", "PushUnit", "Ret"]
    );
    let l = listing(&m, "disc");
    assert!(l.contains(&"IndexRef elem=1 len=3".to_string()), "{l:?}");
    assert_eq!(
        m.const_data,
        [ConstSlot::I32(0), ConstSlot::I32(1), ConstSlot::I32(7)]
    );
}

#[test]
fn option_match_with_trap() {
    // fn unwrap(o: Option<i32>) -> i32 { match o { Some(v) => v, None => trap } }
    let opt = Ty::Option(Box::new(I32));
    let arms = vec![Arm {
        pat: pat(
            PatKind::LangVariant {
                variant: 1,
                value: Some(Box::new(bind(1, I32))),
            },
            opt.clone(),
        ),
        guard: None,
        body: local(1, I32),
    }];
    let body = ex(
        ExprKind::Match {
            scrutinee: b(local(0, opt.clone())),
            arms,
        },
        I32,
    );
    let m = gen_verified(&program(vec![func("u", vec![opt, I32], 1, I32, body)]));
    let l = listing(&m, "u");
    assert!(l.contains(&"Trap 5".to_string()), "{l:?}");
}

#[test]
fn loop_with_break_value() {
    // let mut i = 0; loop { i += 1; if i == 10 { break i * 2; } }
    let label = LabelId(0);
    let inc = ex(
        ExprKind::AssignOp(BinOp::Add, b(local(0, I32)), b(int(1, I32))),
        Ty::Unit,
    );
    let brk = ex(
        ExprKind::Break {
            label,
            value: Some(b(bin(BinOp::Mul, local(0, I32), int(2, I32)))),
        },
        Ty::Never,
    );
    let cond = ex(
        ExprKind::If {
            cond: b(bin(BinOp::Eq, local(0, I32), int(10, I32))),
            then: b(block(vec![Stmt::Expr(brk)], None, Ty::Never)),
            otherwise: None,
        },
        Ty::Unit,
    );
    let lp = ex(
        ExprKind::Loop {
            label,
            body: b(block(
                vec![Stmt::Expr(inc), Stmt::Expr(cond)],
                None,
                Ty::Unit,
            )),
        },
        I32,
    );
    let body = block(vec![let_(0, I32, int(0, I32))], Some(lp), I32);
    let m = gen_verified(&program(vec![func("count", vec![I32], 0, I32, body)]));
    let f = m.function("count").unwrap();
    assert_eq!(f.local_slots, 2); // i + loop result temp
    assert_eq!(
        listing(&m, "count"),
        [
            "PushSmallI32 0",
            "StoreLocal @0",
            "LoadLocal @0",
            "PushSmallI32 1",
            "Arith add i32",
            "StoreLocal @0",
            "LoadLocal @0",
            "PushSmallI32 10",
            "Cmp eq i32",
            "JumpIfFalse 2",
            "LoadLocal @0",
            "PushSmallI32 2",
            "Arith mul i32",
            "Ret"
        ]
    );
}

#[test]
fn calls_and_reachability() {
    let add = func(
        "add",
        vec![I32, I32],
        2,
        I32,
        bin(BinOp::Add, local(0, I32), local(1, I32)),
    );
    let mut unused = func(
        "prelude_unused",
        vec![],
        0,
        Ty::Unit,
        block(vec![], None, Ty::Unit),
    );
    unused.prelude = true;
    let mut helper = func("prelude_used", vec![I32], 1, I32, local(0, I32));
    helper.prelude = true;
    let call = |f: u32, args: Vec<Expr>| {
        ex(
            ExprKind::Call {
                callee: Callee::Fn(FnId(f)),
                args,
            },
            I32,
        )
    };
    let main = func(
        "main",
        vec![],
        0,
        I32,
        call(0, vec![int(1, I32), call(3, vec![int(2, I32)])]),
    );
    let fptr = func(
        "via_ptr",
        vec![],
        0,
        I32,
        ex(
            ExprKind::Call {
                callee: Callee::Indirect(b(ex(
                    ExprKind::FnPtr(FnId(0)),
                    Ty::FnPtr(vec![I32, I32], Box::new(I32)),
                ))),
                args: vec![int(1, I32), int(2, I32)],
            },
            I32,
        ),
    );
    let m = gen_verified(&program(vec![add, unused, main, helper, fptr]));
    let names: Vec<&str> = m.functions.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["add", "main", "prelude_used", "via_ptr"]);
    assert_eq!(m.function_index(FnId(1)), None);
    assert_eq!(m.function_index(FnId(3)), Some(2));
    assert_eq!(
        listing(&m, "main"),
        [
            "PushSmallI32 1",
            "PushSmallI32 2",
            "CallN 2",
            "CallN 0",
            "Ret"
        ]
    );
    assert_eq!(
        listing(&m, "via_ptr"),
        [
            "PushFn 0",
            "PushSmallI32 1",
            "PushSmallI32 2",
            "CallIndirect params=2 rets=1",
            "Ret"
        ]
    );
}

#[test]
fn array_index() {
    let arr = Ty::Array(Box::new(I32), 4);
    let dynamic = func(
        "dynamic",
        vec![arr.clone(), USIZE],
        2,
        I32,
        ex(
            ExprKind::Index(b(local(0, arr.clone())), b(local(1, USIZE))),
            I32,
        ),
    );
    let fixed = func(
        "fixed",
        vec![arr.clone()],
        1,
        I32,
        ex(
            ExprKind::Index(b(local(0, arr.clone())), b(int(2, USIZE))),
            I32,
        ),
    );
    let len = func(
        "len",
        vec![arr.clone()],
        1,
        USIZE,
        ex(ExprKind::Len(b(local(0, arr.clone()))), USIZE),
    );
    let m = gen_verified(&program(vec![dynamic, fixed, len]));
    assert_eq!(
        listing(&m, "dynamic"),
        [
            "LocalRef 0",
            "LoadLocal @4",
            "IndexRef elem=1 len=4",
            "RefLoad 1 @0",
            "Ret"
        ]
    );
    assert_eq!(listing(&m, "fixed"), ["LoadLocal @2", "Ret"]);
    assert_eq!(listing(&m, "len"), ["PushConst u32 4", "Ret"]);
}

#[test]
fn slices() {
    // fn tail(a: &[i32; 4]) -> &[i32] { &(*a)[1..] }  then index it
    let arr = Ty::Array(Box::new(I32), 4);
    let aref = Ty::reference(false, arr.clone());
    let sref = Ty::reference(false, Ty::Slice(Box::new(I32)));
    let sub = ex(
        ExprKind::SubSlice {
            base: b(ex(ExprKind::Deref(b(local(0, aref.clone()))), arr.clone())),
            start: Some(b(int(1, USIZE))),
            end: None,
            inclusive: false,
        },
        sref.clone(),
    );
    let tail = func("tail", vec![aref.clone()], 1, sref.clone(), sub);
    let deref_s = ex(
        ExprKind::Deref(b(local(0, sref.clone()))),
        Ty::Slice(Box::new(I32)),
    );
    let index = func(
        "at",
        vec![sref.clone(), USIZE],
        2,
        I32,
        ex(ExprKind::Index(b(deref_s.clone()), b(local(1, USIZE))), I32),
    );
    let len = func(
        "len",
        vec![sref.clone()],
        1,
        USIZE,
        ex(ExprKind::Len(b(deref_s)), USIZE),
    );
    let unsize = func(
        "unsize",
        vec![aref.clone()],
        1,
        sref.clone(),
        ex(ExprKind::Unsize(b(local(0, aref))), sref),
    );
    let m = gen_verified(&program(vec![tail, index, len, unsize]));
    let t = m.function("tail").unwrap();
    assert_eq!(t.ret_slots, 2);
    assert_eq!(
        listing(&m, "at"),
        [
            "LoadSlots 2 @0",
            "LoadLocal @2",
            "IndexRefDyn elem=1",
            "RefLoad 1 @0",
            "Ret"
        ]
    );
    assert_eq!(
        listing(&m, "unsize"),
        ["LoadLocal @0", "PushConst u32 4", "Ret"]
    );
}

#[test]
fn consts_and_statics() {
    let table_ty = Ty::Array(Box::new(I64), 2);
    let program = Program {
        adts: vec![point_adt(), shape_adt()],
        fns: vec![
            func("k", vec![], 0, I32, ex(ExprKind::Const(DefId(50)), I32)),
            func(
                "s",
                vec![USIZE],
                1,
                I64,
                ex(
                    ExprKind::Index(
                        b(ex(ExprKind::Static(DefId(51)), table_ty.clone())),
                        b(local(0, USIZE)),
                    ),
                    I64,
                ),
            ),
        ],
        consts: vec![
            ConstDef {
                def: DefId(50),
                name: "K".into(),
                ty: I32,
                value: ConstValue::Int(100_000),
                is_static: false,
            },
            ConstDef {
                def: DefId(51),
                name: "T".into(),
                ty: table_ty,
                value: ConstValue::Array(vec![ConstValue::Int(-1), ConstValue::Int(5)]),
                is_static: true,
            },
        ],
        views: Vec::new(),
    };
    let m = gen_verified(&program);
    assert_eq!(listing(&m, "k"), ["PushConst i32 100000", "Ret"]);
    assert_eq!(
        listing(&m, "s"),
        [
            "ConstRef 0",
            "LoadLocal @0",
            "IndexRef elem=2 len=2",
            "RefLoad 2 @0",
            "Ret"
        ]
    );
    assert_eq!(
        m.const_data,
        [
            ConstSlot::Word(u32::MAX),
            ConstSlot::Word(u32::MAX),
            ConstSlot::Word(5),
            ConstSlot::Word(0)
        ]
    );
}

#[test]
fn let_else_and_tuple_destructure() {
    // fn f(o: Option<(i32, i32)>) -> i32 { let Some((a, b)) = o else { return 0 }; a + b }
    let pair = Ty::Tuple(vec![I32, I32]);
    let opt = Ty::Option(Box::new(pair.clone()));
    let p = pat(
        PatKind::LangVariant {
            variant: 1,
            value: Some(Box::new(pat(
                PatKind::Tuple(vec![bind(1, I32), bind(2, I32)]),
                pair,
            ))),
        },
        opt.clone(),
    );
    let stmt = Stmt::Let {
        pat: p,
        init: Some(local(0, opt.clone())),
        otherwise: Some(b(ex(ExprKind::Return(Some(b(int(0, I32)))), Ty::Never))),
    };
    let body = block(
        vec![stmt],
        Some(bin(BinOp::Add, local(1, I32), local(2, I32))),
        I32,
    );
    let m = gen_verified(&program(vec![func("f", vec![opt, I32, I32], 1, I32, body)]));
    let l = listing(&m, "f");
    assert!(l.contains(&"LoadLocal @2".to_string()), "{l:?}");
    assert_eq!(l.iter().filter(|x| *x == "Ret").count(), 2);
}

#[test]
fn logic_and_if() {
    // fn f(a: bool, b: bool) -> i32 { if a && !b { 1 } else { 2 } }
    let cond = ex(
        ExprKind::Logic(
            LogicOp::And,
            b(local(0, Ty::Bool)),
            b(ex(
                ExprKind::Unary(UnOp::Not, b(local(1, Ty::Bool))),
                Ty::Bool,
            )),
        ),
        Ty::Bool,
    );
    let body = ex(
        ExprKind::If {
            cond: b(cond),
            then: b(int(1, I32)),
            otherwise: Some(b(int(2, I32))),
        },
        I32,
    );
    let m = gen_verified(&program(vec![func(
        "f",
        vec![Ty::Bool, Ty::Bool],
        2,
        I32,
        body,
    )]));
    assert_eq!(
        listing(&m, "f"),
        [
            "LoadLocal @0",
            "JumpIfFalse 5",
            "LoadLocal @1",
            "Not",
            "Jump 6",
            "PushFalse",
            "JumpIfFalse 9",
            "PushSmallI32 1",
            "Jump 10",
            "PushSmallI32 2",
            "Ret"
        ]
    );
}

#[test]
fn intrinsics_and_natives() {
    let s = Ty::reference(false, Ty::Str);
    let len = ex(
        ExprKind::Call {
            callee: Callee::Intrinsic("f32::sqrt".into()),
            args: vec![ex(ExprKind::Lit(Lit::Float(2.0)), Ty::Float(FloatTy::F32))],
        },
        Ty::Float(FloatTy::F32),
    );
    let strlen = ex(ExprKind::Len(b(local(0, s.clone()))), USIZE);
    let m = gen_verified(&program(vec![
        func("sqrt", vec![], 0, Ty::Float(FloatTy::F32), len),
        func("strlen", vec![s.clone()], 1, USIZE, strlen),
        func(
            "lit",
            vec![],
            0,
            s.clone(),
            ex(ExprKind::Lit(Lit::Str("hi".into())), s),
        ),
    ]));
    let l = listing(&m, "sqrt");
    let id = super::intrinsics::intrinsic_id("f32::sqrt").unwrap();
    assert_eq!(l[0], "PushConst f32 2");
    assert_eq!(l[1], format!("NativeCall lang#{id} (1 -> 1)"));
    assert_eq!(listing(&m, "strlen"), ["LoadLocal @0", "StrLen", "Ret"]);
    assert_eq!(listing(&m, "lit"), ["PushConst str \"hi\"", "Ret"]);

    let bad = func(
        "bad",
        vec![],
        0,
        Ty::Unit,
        ex(
            ExprKind::Call {
                callee: Callee::Intrinsic("nope::nope".into()),
                args: vec![],
            },
            Ty::Unit,
        ),
    );
    let err = generate(&program(vec![bad])).unwrap_err();
    assert!(err[0].contains("unknown intrinsic"), "{err:?}");
}

#[test]
fn error_types_are_rejected() {
    let f = func(
        "e",
        vec![Ty::Error],
        1,
        Ty::Unit,
        block(vec![], None, Ty::Unit),
    );
    assert!(generate(&program(vec![f])).is_err());
}

// ---- execution through the VM ------------------------------------------------

mod exec {
    use std::rc::Rc;

    use mirui::app::App;
    use mirvm::error::{TrapCode, VmError};
    use mirvm::runtime::{FnId as VmFnId, VmRuntime};
    use mirvm::val::Val;

    use super::*;

    /// Generate, load and call `name` with `args`; returns `ret_slots` slots.
    fn run(p: &Program, name: &str, args: &[Val]) -> Result<Vec<Val>, VmError> {
        let m = gen_verified(p);
        let f = m
            .functions
            .iter()
            .position(|f| f.name == name)
            .expect("function");
        let ret = usize::from(m.functions[f].ret_slots);
        let mut builder = ModuleBuilder::new();
        m.emit_into(&mut builder, 0).expect("emit");
        let mut app = App::headless(64, 64);
        app.world.insert_resource(VmRuntime::new());
        let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())).expect("load");
        let mut out = vec![Val::UNIT; ret];
        VmRuntime::call_slots(&mut app.world, id, VmFnId(f as u16), args, &mut out)?;
        Ok(out)
    }

    fn i32s(out: &[Val]) -> Vec<i32> {
        out.iter().map(|v| v.data as i32).collect()
    }

    fn u64_of(out: &[Val]) -> u64 {
        u64::from(out[0].data) | (u64::from(out[1].data) << 32)
    }

    fn trap_of(r: Result<Vec<Val>, VmError>) -> TrapCode {
        match r {
            Err(VmError::Trap(info)) => info.code,
            other => panic!("expected a trap, got {other:?}"),
        }
    }

    #[test]
    fn arithmetic_runs() {
        let p = program(vec![
            func(
                "add",
                vec![I32, I32],
                2,
                I32,
                bin(BinOp::Add, local(0, I32), local(1, I32)),
            ),
            func(
                "u8",
                vec![U8],
                1,
                U8,
                bin(BinOp::Add, local(0, U8), int(100, U8)),
            ),
            func(
                "i64",
                vec![I64],
                1,
                I64,
                bin(BinOp::Mul, local(0, I64), int(1 << 40, I64)),
            ),
        ]);
        assert_eq!(
            i32s(&run(&p, "add", &[Val::i32(2), Val::i32(-5)]).unwrap()),
            [-3]
        );
        assert_eq!(run(&p, "u8", &[Val::u32(200)]).unwrap()[0].data, 44);
        let out = run(&p, "i64", &[Val::word(3), Val::word(0)]).unwrap();
        assert_eq!(u64_of(&out), 3 << 40);
    }

    #[test]
    fn struct_and_reference_run() {
        // fn bump(p: &mut Point) { p.x += 1 }
        let rty = Ty::reference(true, POINT);
        let deref = ex(ExprKind::Deref(b(local(0, rty.clone()))), POINT);
        let field = ex(ExprKind::Field(b(deref), 0), I32);
        let bump = func(
            "bump",
            vec![rty.clone()],
            1,
            Ty::Unit,
            ex(
                ExprKind::AssignOp(BinOp::Add, b(field), b(int(1, I32))),
                Ty::Unit,
            ),
        );
        // fn g() -> i32 { let p = Point { x: 41, y: 2 }; bump(&mut p); p.x }
        let lit = ex(
            ExprKind::Adt {
                ty: POINT,
                variant: 0,
                fields: vec![int(41, I32), int(2, I64)],
            },
            POINT,
        );
        let call = ex(
            ExprKind::Call {
                callee: Callee::Fn(FnId(0)),
                args: vec![ex(ExprKind::Ref(true, b(local(0, POINT))), rty)],
            },
            Ty::Unit,
        );
        let g = func(
            "g",
            vec![POINT],
            0,
            I32,
            block(
                vec![let_(0, POINT, lit), Stmt::Expr(call)],
                Some(ex(ExprKind::Field(b(local(0, POINT)), 0), I32)),
                I32,
            ),
        );
        let p = program(vec![bump, g]);
        assert_eq!(i32s(&run(&p, "g", &[]).unwrap()), [42]);
    }

    #[test]
    fn enum_match_runs() {
        let p = program(vec![shape_match_fn()]);
        let area = |args: [Val; 3]| i32s(&run(&p, "area", &args).unwrap())[0];
        assert_eq!(area([Val::u32(2), Val::i32(3), Val::i32(4)]), 12);
        assert_eq!(area([Val::u32(2), Val::i32(-3), Val::i32(4)]), 0);
        assert_eq!(area([Val::u32(1), Val::i32(5), Val::UNIT]), 5);
        assert_eq!(area([Val::u32(0), Val::UNIT, Val::UNIT]), 0);
    }

    #[test]
    fn loop_and_calls_run() {
        let label = LabelId(0);
        let inc = ex(
            ExprKind::AssignOp(BinOp::Add, b(local(0, I32)), b(int(1, I32))),
            Ty::Unit,
        );
        let brk = ex(
            ExprKind::Break {
                label,
                value: Some(b(bin(BinOp::Mul, local(0, I32), int(2, I32)))),
            },
            Ty::Never,
        );
        let cond = ex(
            ExprKind::If {
                cond: b(bin(BinOp::Eq, local(0, I32), int(10, I32))),
                then: b(block(vec![Stmt::Expr(brk)], None, Ty::Never)),
                otherwise: None,
            },
            Ty::Unit,
        );
        let lp = ex(
            ExprKind::Loop {
                label,
                body: b(block(
                    vec![Stmt::Expr(inc), Stmt::Expr(cond)],
                    None,
                    Ty::Unit,
                )),
            },
            I32,
        );
        let count = func(
            "count",
            vec![I32],
            0,
            I32,
            block(vec![let_(0, I32, int(0, I32))], Some(lp), I32),
        );
        let add = func(
            "add",
            vec![I32, I32],
            2,
            I32,
            bin(BinOp::Add, local(0, I32), local(1, I32)),
        );
        let via_ptr = func(
            "via_ptr",
            vec![],
            0,
            I32,
            ex(
                ExprKind::Call {
                    callee: Callee::Indirect(b(ex(
                        ExprKind::FnPtr(FnId(1)),
                        Ty::FnPtr(vec![I32, I32], Box::new(I32)),
                    ))),
                    args: vec![
                        int(7, I32),
                        ex(
                            ExprKind::Call {
                                callee: Callee::Fn(FnId(0)),
                                args: vec![],
                            },
                            I32,
                        ),
                    ],
                },
                I32,
            ),
        );
        let p = program(vec![count, add, via_ptr]);
        assert_eq!(i32s(&run(&p, "count", &[]).unwrap()), [20]);
        assert_eq!(i32s(&run(&p, "via_ptr", &[]).unwrap()), [27]);
    }

    #[test]
    fn arrays_slices_and_statics_run() {
        // fn f(i: usize) -> i32 { let a = [10, 20, 30, 40]; let s = &a[1..]; s[i] }
        let arr = Ty::Array(Box::new(I32), 4);
        let sref = Ty::reference(false, Ty::Slice(Box::new(I32)));
        let lit = ex(
            ExprKind::Array(vec![int(10, I32), int(20, I32), int(30, I32), int(40, I32)]),
            arr.clone(),
        );
        let sub = ex(
            ExprKind::SubSlice {
                base: b(local(1, arr.clone())),
                start: Some(b(int(1, USIZE))),
                end: None,
                inclusive: false,
            },
            sref.clone(),
        );
        let deref = ex(
            ExprKind::Deref(b(local(2, sref.clone()))),
            Ty::Slice(Box::new(I32)),
        );
        let f = func(
            "f",
            vec![USIZE, arr.clone(), sref.clone()],
            1,
            I32,
            block(
                vec![let_(1, arr.clone(), lit), let_(2, sref, sub)],
                Some(ex(ExprKind::Index(b(deref), b(local(0, USIZE))), I32)),
                I32,
            ),
        );
        let table_ty = Ty::Array(Box::new(I64), 2);
        let s = func(
            "s",
            vec![USIZE],
            1,
            I64,
            ex(
                ExprKind::Index(
                    b(ex(ExprKind::Static(DefId(51)), table_ty.clone())),
                    b(local(0, USIZE)),
                ),
                I64,
            ),
        );
        let mut p = program(vec![f, s]);
        p.consts.push(ConstDef {
            def: DefId(51),
            name: "T".into(),
            ty: table_ty,
            value: ConstValue::Array(vec![ConstValue::Int(-1), ConstValue::Int(5)]),
            is_static: true,
        });
        assert_eq!(i32s(&run(&p, "f", &[Val::u32(0)]).unwrap()), [20]);
        assert_eq!(i32s(&run(&p, "f", &[Val::u32(2)]).unwrap()), [40]);
        assert!(matches!(
            trap_of(run(&p, "f", &[Val::u32(3)])),
            TrapCode::OutOfBounds { .. }
        ));
        assert_eq!(u64_of(&run(&p, "s", &[Val::u32(0)]).unwrap()), u64::MAX);
        assert_eq!(u64_of(&run(&p, "s", &[Val::u32(1)]).unwrap()), 5);
    }

    #[test]
    fn let_else_and_traps_run() {
        let pair = Ty::Tuple(vec![I32, I32]);
        let opt = Ty::Option(Box::new(pair.clone()));
        let p = pat(
            PatKind::LangVariant {
                variant: 1,
                value: Some(Box::new(pat(
                    PatKind::Tuple(vec![bind(1, I32), bind(2, I32)]),
                    pair,
                ))),
            },
            opt.clone(),
        );
        let stmt = Stmt::Let {
            pat: p,
            init: Some(local(0, opt.clone())),
            otherwise: Some(b(ex(ExprKind::Return(Some(b(int(-1, I32)))), Ty::Never))),
        };
        let f = func(
            "f",
            vec![opt.clone(), I32, I32],
            1,
            I32,
            block(
                vec![stmt],
                Some(bin(BinOp::Add, local(1, I32), local(2, I32))),
                I32,
            ),
        );
        let t = func(
            "t",
            vec![],
            0,
            I32,
            ex(ExprKind::Trap(TrapKind::UnwrapNone, None), Ty::Never),
        );
        let prog = program(vec![f, t]);
        let some = [Val::u32(1), Val::i32(2), Val::i32(3)];
        assert_eq!(i32s(&run(&prog, "f", &some).unwrap()), [5]);
        let none = [Val::u32(0), Val::UNIT, Val::UNIT];
        assert_eq!(i32s(&run(&prog, "f", &none).unwrap()), [-1]);
        assert!(matches!(trap_of(run(&prog, "t", &[])), TrapCode::User(2)));
    }

    #[test]
    fn or_range_slice_and_str_patterns_run() {
        let lit = |v: i128| pat(PatKind::Lit(Lit::Int(v)), I32);
        let arms = vec![
            Arm {
                pat: pat(PatKind::Or(vec![lit(1), lit(2)]), I32),
                guard: None,
                body: int(10, I32),
            },
            Arm {
                pat: pat(
                    PatKind::Range {
                        lo: Some(Lit::Int(3)),
                        hi: Some(Lit::Int(5)),
                        inclusive: true,
                    },
                    I32,
                ),
                guard: None,
                body: int(20, I32),
            },
            Arm {
                pat: pat(PatKind::Wild, I32),
                guard: None,
                body: int(0, I32),
            },
        ];
        let classify = func(
            "classify",
            vec![I32],
            1,
            I32,
            ex(
                ExprKind::Match {
                    scrutinee: b(local(0, I32)),
                    arms,
                },
                I32,
            ),
        );

        // fn ends(n: usize) -> i32 { let a = [1, 2, 3, 4]; let s = &a[..n];
        //   match s { [first, .., last] => first * 10 + last, _ => -1 } }
        let arr = Ty::Array(Box::new(I32), 4);
        let slice = Ty::Slice(Box::new(I32));
        let sref = Ty::reference(false, slice.clone());
        let sub = ex(
            ExprKind::SubSlice {
                base: b(local(1, arr.clone())),
                start: None,
                end: Some(b(local(0, USIZE))),
                inclusive: false,
            },
            sref.clone(),
        );
        let slice_pat = pat(
            PatKind::Deref(Box::new(pat(
                PatKind::Slice {
                    prefix: vec![bind(3, I32)],
                    rest: Some(Box::new(pat(PatKind::Wild, slice.clone()))),
                    suffix: vec![bind(4, I32)],
                },
                slice,
            ))),
            sref.clone(),
        );
        let arms = vec![
            Arm {
                pat: slice_pat,
                guard: None,
                body: bin(
                    BinOp::Add,
                    bin(BinOp::Mul, local(3, I32), int(10, I32)),
                    local(4, I32),
                ),
            },
            Arm {
                pat: pat(PatKind::Wild, sref.clone()),
                guard: None,
                body: int(-1, I32),
            },
        ];
        let ends = func(
            "ends",
            vec![USIZE, arr.clone(), sref.clone(), I32, I32],
            1,
            I32,
            block(
                vec![
                    let_(
                        1,
                        arr.clone(),
                        ex(
                            ExprKind::Array(vec![
                                int(1, I32),
                                int(2, I32),
                                int(3, I32),
                                int(4, I32),
                            ]),
                            arr,
                        ),
                    ),
                    let_(2, sref.clone(), sub),
                ],
                Some(ex(
                    ExprKind::Match {
                        scrutinee: b(local(2, sref)),
                        arms,
                    },
                    I32,
                )),
                I32,
            ),
        );

        // fn is_a(flag: bool) -> i32 { let s = if flag { "a" } else { "b" }; match s { "a" => 1, _ => 2 } }
        let str_ty = Ty::reference(false, Ty::Str);
        let s_lit = |v: &str| ex(ExprKind::Lit(Lit::Str(v.into())), str_ty.clone());
        let choose = ex(
            ExprKind::If {
                cond: b(local(0, Ty::Bool)),
                then: b(s_lit("a")),
                otherwise: Some(b(s_lit("b"))),
            },
            str_ty.clone(),
        );
        let arms = vec![
            Arm {
                pat: pat(PatKind::Lit(Lit::Str("a".into())), str_ty.clone()),
                guard: None,
                body: int(1, I32),
            },
            Arm {
                pat: pat(PatKind::Wild, str_ty.clone()),
                guard: None,
                body: int(2, I32),
            },
        ];
        let is_a = func(
            "is_a",
            vec![Ty::Bool, str_ty.clone()],
            1,
            I32,
            block(
                vec![let_(1, str_ty.clone(), choose)],
                Some(ex(
                    ExprKind::Match {
                        scrutinee: b(local(1, str_ty)),
                        arms,
                    },
                    I32,
                )),
                I32,
            ),
        );

        let p = program(vec![classify, ends, is_a]);
        let c = |v: i32| i32s(&run(&p, "classify", &[Val::i32(v)]).unwrap())[0];
        assert_eq!([c(1), c(2), c(3), c(5), c(6), c(0)], [10, 10, 20, 20, 0, 0]);
        let e = |n: u32| i32s(&run(&p, "ends", &[Val::u32(n)]).unwrap())[0];
        assert_eq!([e(4), e(2), e(1), e(0)], [14, 12, -1, -1]);
        let a = |f: bool| i32s(&run(&p, "is_a", &[Val::bool(f)]).unwrap())[0];
        assert_eq!([a(true), a(false)], [1, 2]);
    }

    #[test]
    fn fixed_arithmetic_runs() {
        static FIXED: mirui_schema::api::TypeDesc = mirui_schema::api::TypeDesc {
            name: "Fixed",
            generics: &[],
            kind: mirui_schema::api::TypeKind::Opaque { slots: 1 },
            derives: mirui_schema::api::Derives::NONE,
        };
        let fx = Ty::Extern(ExternTy {
            namespace: "mirui",
            desc: &FIXED,
            arg: None,
        });
        let half = ex(ExprKind::Lit(Lit::Float(0.5)), fx.clone());
        let body = bin(BinOp::Mul, local(0, fx.clone()), half);
        let as_int = ex(ExprKind::Cast(b(body)), I32);
        let p = program(vec![func("half", vec![fx], 1, I32, as_int)]);
        let l = listing(&gen_verified(&p), "half");
        assert_eq!(l[1], "PushConst fixed 0.5");
        assert_eq!(l[2], "Arith mul fixed");
        let arg = Val::fixed(mirui::types::Fixed::from_int(9));
        assert_eq!(i32s(&run(&p, "half", &[arg]).unwrap()), [4]);
    }
}

#[test]
fn import_sites_follow_builder_relocation() {
    let mut builder = ModuleBuilder::new();
    let dep = builder.add_native_dependency("ext", 1, 42);
    builder.add_native_import(dep, 4, 1, 0);
    let span = miril::diag::Span::of_node(
        miril::diag::FileId(1),
        &syn::parse_str::<syn::Expr>("click()").unwrap(),
    );
    let import = |local_id| NativeImport {
        namespace: "ext".to_string(),
        version: 1,
        fingerprint: 42,
        local_id,
        param_slots: 1,
        ret_slots: 0,
    };
    let module = CodegenModule {
        native_imports: vec![import(8), import(7)],
        native_uses: vec![(0, span), (1, span)],
        ..Default::default()
    };
    let mut uses = Vec::new();
    module
        .emit_with_uses(&mut builder, 0, Some(&mut uses))
        .unwrap();
    assert_eq!(uses, vec![(1, span), (2, span)]);
}
