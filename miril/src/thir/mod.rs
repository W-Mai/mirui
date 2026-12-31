//! Typed, normalized intermediate representation consumed by the code generator.
//!
//! Every expression carries its final type. Method calls are resolved to the
//! function they call (static dispatch), operators on user types are calls to
//! their trait impls, and the following are already lowered away:
//! closures and iterator chains (to loops), `?` (to `match`), `for` (to
//! `loop`), `while` / `while let` / `if let` / `let else` (to `loop` / `match`),
//! `Option` / `Result` helper methods (to `match`), and struct update syntax.

pub mod ty;

use mirui_schema::api::CallableRef;

use crate::diag::Span;
use crate::hir::DefId;
pub use ty::{ExternTy, FloatTy, IntTy, ModelTy, Ty};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LabelId(pub u32);

/// Index into [`Program::fns`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FnId(pub u32);

#[derive(Clone, Debug)]
pub struct LocalDecl {
    pub name: String,
    pub ty: Ty,
    pub mutable: bool,
    pub span: Span,
}

/// Function body.
#[derive(Clone, Debug)]
pub struct Body {
    /// One local per parameter, in order (receiver first).
    pub params: Vec<LocalId>,
    pub locals: Vec<LocalDecl>,
    pub value: Expr,
}

impl Body {
    pub fn local(&self, id: LocalId) -> &LocalDecl {
        &self.locals[id.0 as usize]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    Bool(bool),
    /// Integer value; the expression type gives the width.
    Int(i128),
    /// Float value; `f32` literals are rounded to `f32` precision.
    Float(f64),
    Char(char),
    Str(String),
    Bytes(Vec<u8>),
    Unit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl BinOp {
    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            Self::Eq | Self::Ne | Self::Lt | Self::Le | Self::Gt | Self::Ge
        )
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::Div => "/",
            Self::Rem => "%",
            Self::BitAnd => "&",
            Self::BitOr => "|",
            Self::BitXor => "^",
            Self::Shl => "<<",
            Self::Shr => ">>",
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogicOp {
    And,
    Or,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

/// Panic-like conditions that abort the current callback (design D6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrapKind {
    Panic,
    Unreachable,
    Todo,
    AssertFailed,
    UnwrapNone,
    UnwrapErr,
    Expect,
}

/// What a call targets.
#[derive(Clone, Debug)]
pub enum Callee {
    /// A function defined in the module or the language prelude.
    Fn(FnId),
    /// Body provided by the code generator (`#[intrinsic]` prelude items and
    /// built-in operations on `Vec`, slices and strings). The name is
    /// `Type::method`, e.g. `str::len`, `f32::sqrt`, `Vec::push`.
    Intrinsic(String),
    /// A native callable from an API description.
    Native {
        namespace: &'static str,
        id: u16,
        item: CallableRef,
    },
    /// Call through a `fn` pointer value.
    Indirect(Box<Expr>),
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: Ty,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Lit(Lit),
    Local(LocalId),
    /// Value of a `const` item (already evaluated, see [`Program::consts`]).
    Const(DefId),
    /// Place of a `static` item.
    Static(DefId),
    /// A function used as a `fn` pointer value.
    FnPtr(FnId),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// Short-circuit `&&` / `||`.
    Logic(LogicOp, Box<Expr>, Box<Expr>),
    /// `place = value`.
    Assign(Box<Expr>, Box<Expr>),
    /// `place op= value` on primitive types.
    AssignOp(BinOp, Box<Expr>, Box<Expr>),
    /// Numeric / char / bool / fieldless-enum cast to `self.ty`.
    Cast(Box<Expr>),
    Call {
        callee: Callee,
        args: Vec<Expr>,
    },
    /// Field `index` of a struct, tuple or tuple struct (place when the base is).
    Field(Box<Expr>, u32),
    /// Bounds-checked element access on an array, slice or `Vec` (place).
    Index(Box<Expr>, Box<Expr>),
    /// `&base[start..end]` style sub-slice of an array, slice, `Vec` or `str`.
    /// `None` bounds are the start / end of the sequence.
    SubSlice {
        base: Box<Expr>,
        start: Option<Box<Expr>>,
        end: Option<Box<Expr>>,
        inclusive: bool,
    },
    /// `*expr` (place).
    Deref(Box<Expr>),
    /// `&place` / `&mut place`. A non-place operand is first stored in a temporary.
    Ref(bool, Box<Expr>),
    /// Coerce `&[T; N]` (or `&Vec<T>`) to `&[T]`.
    Unsize(Box<Expr>),
    /// Construct a struct or an enum variant. `fields` follow declaration order.
    Adt {
        ty: Ty,
        variant: u32,
        fields: Vec<Expr>,
    },
    /// `Some(x)` / `None` / `Ok(x)` / `Err(e)`: variant of a language enum
    /// (`Option`: None = 0, Some = 1; `Result`: Ok = 0, Err = 1).
    LangVariant {
        variant: u32,
        value: Option<Box<Expr>>,
    },
    Tuple(Vec<Expr>),
    Array(Vec<Expr>),
    Repeat(Box<Expr>, u32),
    /// `Vec` literal (`vec![..]`).
    VecLit(Vec<Expr>),
    /// `vec![x; n]`.
    VecRepeat(Box<Expr>, Box<Expr>),
    /// Declaration index of an enum value's variant (`u32`).
    VariantIndex(Box<Expr>),
    /// Length of an array, slice, `Vec` or `str` (place operand).
    Len(Box<Expr>),
    Block(Block),
    If {
        cond: Box<Expr>,
        then: Box<Expr>,
        otherwise: Option<Box<Expr>>,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<Arm>,
    },
    Loop {
        label: LabelId,
        body: Box<Expr>,
    },
    Break {
        label: LabelId,
        value: Option<Box<Expr>>,
    },
    Continue(LabelId),
    Return(Option<Box<Expr>>),
    /// Abort the current callback, with an optional message (`&str` or `String`).
    Trap(TrapKind, Option<Box<Expr>>),
    /// `for row in query` in a `#[system]`: `body` runs once per entity that
    /// matches `filter`, held in the `Entity` local `entity`; `break` and
    /// `continue` to `label` leave and advance it.
    Query {
        filter: QueryFilter,
        entity: LocalId,
        label: LabelId,
        body: Box<Expr>,
    },
    /// The component `comp` on the entity in local `entity`, as the
    /// reference the expression's type names.
    ComponentRow {
        entity: LocalId,
        comp: CompRef,
    },
    /// The described resource of a `res!(mut T)` parameter, as the `&mut T`
    /// the expression's type names: `get` is its `ResourceGet` callable,
    /// `ResourceSet` follows it (and `ResourceTryGet` that).
    ResourceRow {
        namespace: &'static str,
        get: u16,
    },
    /// Whether the entity in local `entity` has component `comp` (`bool`).
    HasComponent {
        entity: LocalId,
        comp: CompRef,
    },
    /// The payload of the `#[event]` struct an `#[event]` handler is
    /// running for.
    ModuleEvent(DefId),
    /// Handle to the module's registered `#[model]` instance (`&M`).
    ModelHandle(DefId),
    /// A `commands!` call of a `#[system]`, staged until the system ends;
    /// `args` starts with the target entity.
    Command {
        op: CommandOp,
        args: Vec<Expr>,
        /// Initializers are separate from the arguments evaluated at staging.
        requirements: Vec<CommandRequirement>,
    },
    /// The `ui!` tree a `#[compose]` builds under the parent it is mounted
    /// on.
    Ui(Box<UiTree>),
    /// Expression whose type checking failed (never reaches the code generator).
    Error,
}

/// A native callable an API description lists.
#[derive(Clone, Debug)]
pub struct NativeRef {
    pub namespace: &'static str,
    pub id: u16,
    pub item: CallableRef,
}

/// The nodes of a `ui!` tree, in source order.
#[derive(Clone, Debug)]
pub struct UiTree {
    /// Owned preview locals bound to singleton model roles in this tree.
    pub preview_models: Vec<(LocalId, DefId)>,
    pub nodes: Vec<UiNode>,
}

#[derive(Clone, Debug)]
pub enum UiNode {
    Widget(WidgetNode),
    Branches(UiBranches),
    Walk(UiWalk),
    ListWalk(UiListWalk),
    Compose(UiCompose),
    NativeCompose(NativeComposeCall),
}

/// A call of a described native `#[compose(export)]` in a `ui!` tree, mounted
/// via `CallableRef::ComposeMount` (`BlueprintOp::SpawnNative` + `PopWidget`)
/// with any reactive `$` arguments forwarded via `CallableRef::ComposePropSet`
/// (`BlueprintOp::BindStatefulProp`).
#[derive(Clone, Debug)]
pub struct NativeComposeCall {
    pub span: Span,
    pub mount: NativeRef,
    pub args: Vec<NativeComposeArg>,
}

/// One positional argument to a [`NativeComposeCall`].
#[derive(Clone, Debug)]
pub struct NativeComposeArg {
    pub value: Expr,
    /// Present when passed reactively (`$`) to a `prop!(T)` parameter.
    pub prop_set: Option<NativeRef>,
}

/// A call of a `#[compose]` of the module in a `ui!` tree, mounted under
/// the enclosing node with `args`, its arguments other than its models,
/// each evaluated once. (A call given a live `prop!` value is expanded in
/// place instead.)
#[derive(Clone, Debug)]
pub struct UiCompose {
    pub span: Span,
    pub callee: FnId,
    pub args: Vec<Expr>,
}

/// A `walk` of a `ui!` tree over an integer range: `body` is built once
/// per row, `index` holding the row's index from `0`. `bind`, when the loop
/// variable is not `index` itself, gives it its value from the index; it
/// runs before each value of the body is evaluated. Without `$`, `count`
/// (an `i32`) is read once and the rows are built in place; with `$` the
/// rows follow it, reused by index as the native expansion reuses them.
#[derive(Clone, Debug)]
pub struct UiWalk {
    pub reactive: bool,
    pub count: Expr,
    pub index: LocalId,
    pub bind: Option<Expr>,
    pub body: Vec<UiNode>,
}

/// A reactive `walk` of a `ui!` tree over a `ModelList<M>` field of a model,
/// keyed by item identity via `BlueprintOp::BindListWalk`.
/// `owner` evaluates to the owner's model handle, `(owner_adt, field)` names
/// the `ModelList` field in the owner's schema, `item` is the local receiving
/// the row's item handle (`var_arg_idx`), and `bind` (when walking `.entries()`)
/// binds the `(ModelItemId, &Item)` tuple from `item`.
#[derive(Clone, Debug)]
pub struct UiListWalk {
    pub owner: Expr,
    pub owner_adt: DefId,
    pub field: u32,
    pub item: LocalId,
    pub bind: Option<Expr>,
    pub body: Vec<UiNode>,
}

/// An `if` of a `ui!` tree: `select` (an `i32`) is the index of the arm
/// to mount, or `-1` for none. Without `$` it is evaluated once and the
/// chosen arm runs in place; with `$` every arm is built as a cached
/// branch and `select` re-runs in an effect.
#[derive(Clone, Debug)]
pub struct UiBranches {
    pub reactive: bool,
    pub select: Expr,
    pub arms: Vec<Vec<UiNode>>,
    /// Per arm, what gives its pattern's bindings their values (a block of
    /// one `let pat = scrutinee else { unreachable!() };`, whose locals
    /// stay assigned): run before each value of the arm is evaluated.
    pub binds: Vec<Option<Expr>>,
}

/// A widget the catalog describes: built under the enclosing node, then
/// given its props in source order, its event bindings, then its children.
#[derive(Clone, Debug)]
pub struct WidgetNode {
    /// The literal registry key and its declaration in the UI source.
    pub literal_id: Option<(String, Span)>,
    pub name: String,
    /// The node the widget is attached to, as its build receives it.
    pub parent: LocalId,
    /// The widget entity its build makes.
    pub entity: LocalId,
    /// The described native calls building the widget, in the order the
    /// native expansion makes them: the spawn assigned to `entity`, the
    /// builder steps, the layout, the construction steps, the component
    /// inserts, then attaching it to `parent`.
    pub build: Vec<Expr>,
    /// The `#[component]` structs of the module its `[..]` list attaches,
    /// each with its value.
    pub components: Vec<(DefId, Expr)>,
    /// The run of a `class: $ ..` binding, in an effect on `entity`:
    /// replacing its class list with the value read.
    pub class_bind: Option<Box<Expr>>,
    /// A `style: $ ..` binding.
    pub style_bind: Option<Box<StyleBind>>,
    /// The run of a `$` text binding, in an effect on `entity`.
    pub text_bind: Option<Box<Expr>>,
    pub props: Vec<UiProp>,
    /// `on E(..)` bindings, in source order.
    pub events: Vec<UiEvent>,
    /// `on CreatePage(|ev| ui!(..))` of a page widget.
    pub pages: Option<Box<PageBuild>>,
    /// Static string literal `src:` on an `Image` widget, used to resolve
    /// co-packaged `.mirx` vector assets via `PropId::ImageSource`.
    pub bundle_image_src: Option<String>,
    pub children: Vec<UiNode>,
    pub span: Span,
}

/// How a [`UiProp`] applies its value.
#[derive(Clone, Debug)]
pub enum PropApply {
    /// Through the prop's apply callable.
    Prop(NativeRef),
    /// The value is the described call, run with the bind role given
    /// (`page:` and `transition:` of a page widget, through their erased
    /// setters).
    Call(mirui_schema::prop::PropertyEffectRole),
    /// A `@(...)` layout-responsive call (`style: @(...)`, `class: @(...)`)
    /// whose expression runs with `entity` and layout dependency locals bound
    /// and returns `bool` reporting whether the widget changed.
    ResponsiveCall,
}

/// How a [`PageBuild`] construction callback receives its payload and binds
/// to its host widget.
#[derive(Clone, Debug)]
pub enum ConstructionKind {
    /// Built-in `CreatePage`: route slots come from `LoadEventField(5..)` and
    /// bind to `EventId::CreatePage`.
    CreatePage,
    /// Described `WidgetConstruction` event (such as `LazyList::CreateCell`):
    /// payload comes from `payload` (`EventPayload`) and binds via `bind`
    /// (`EventBind`).
    Described { bind: NativeRef, payload: NativeRef },
}

/// The subtree a widget builds on a construction callback (`CreatePage` or
/// `CreateCell`): `nodes`, built with local `route` holding the callback's
/// payload (the route or `CreateCell` event) and optional leading `let`
/// bindings `binds`, under the parent root the widget asks for.
#[derive(Clone, Debug)]
pub struct PageBuild {
    pub span: Span,
    pub kind: ConstructionKind,
    pub route: LocalId,
    pub binds: Option<Expr>,
    pub nodes: Vec<UiNode>,
}

/// The run of a `style: $ ..` binding, in an effect on the widget: `apply`
/// reads the preset and applies it over the fields in local `applied`, the
/// result of the previous run (0 before the first), with `initial` set on
/// the first run; it returns the fields it applies.
#[derive(Clone, Debug)]
pub struct StyleBind {
    pub apply: Expr,
    pub applied: LocalId,
    pub initial: LocalId,
}

/// `on E ..`: `bind` names the event `handler` is installed for on the
/// widget.
#[derive(Clone, Debug)]
pub struct UiEvent {
    pub span: Span,
    pub bind: UiBind,
    pub handler: UiHandler,
    /// The event's option arguments (`count` in `on Tap(2)`), typed as the
    /// described options; empty for the default options.
    pub options: Vec<Expr>,
    /// The handler stages commands, committed after it runs.
    pub deferred: bool,
}

/// The event of a binding.
#[derive(Clone, Debug)]
pub enum UiBind {
    /// A described event: its `EventBind` callable.
    Native(NativeRef),
    /// `on Ping::EVENT`: an `#[event]` struct of the module.
    Module(DefId),
}

/// What an event binding runs.
#[derive(Clone, Debug)]
pub enum UiHandler {
    /// `handler::callback(args)`: the typed `#[event]` function, and its
    /// installation arguments, evaluated when the binding is installed (a
    /// model argument is the compose's model parameter).
    Fn { handler: FnId, args: Vec<Expr> },
    /// `on E { .. }` or `on E(|event| ..)`: the closure's body, run with
    /// the compose's parameters as they were when the binding was
    /// installed; its parameter borrows the event's payload.
    Inline(Expr),
}

impl UiHandler {
    /// The expressions of the handler, in source order.
    pub fn exprs(&self) -> impl Iterator<Item = &Expr> {
        match self {
            UiHandler::Fn { args, .. } => args.iter().collect::<Vec<_>>(),
            UiHandler::Inline(body) => vec![body],
        }
        .into_iter()
    }

    /// [`Self::exprs`], mutably.
    pub fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        match self {
            UiHandler::Fn { args, .. } => args.iter_mut().collect::<Vec<_>>(),
            UiHandler::Inline(body) => vec![body],
        }
        .into_iter()
    }
}

/// One prop value: applied through its `PropApply` or `CommonPropApply`
/// callable with `value` of the prop's type, or a unit `value` making the
/// call itself.
#[derive(Clone, Debug)]
pub struct UiProp {
    pub span: Span,
    pub apply: PropApply,
    pub value: Expr,
    /// A `$` value: applied in an effect that re-runs when what it read
    /// changes.
    pub reactive: bool,
    /// A `@` value: applied in the widget's layout binding each time the
    /// sizes it depends on change, with each size in its local.
    pub layout: Vec<LayoutDep>,
}

/// Which widget a `@` layout dependency reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutDepSource {
    SelfNode,
    Parent,
    Named(String),
}

/// A size a `@` value reads: the width or height of self, parent, or the
/// widget with `id` `named`, in `local` (a `Fixed`).
#[derive(Clone, Debug)]
pub struct LayoutDep {
    pub source: LayoutDepSource,
    pub height: bool,
    pub local: LocalId,
}

impl UiTree {
    /// The expressions of the tree, in source order.
    pub fn exprs(&self) -> Vec<&Expr> {
        fn go<'a>(nodes: &'a [UiNode], out: &mut Vec<&'a Expr>) {
            for node in nodes {
                match node {
                    UiNode::Widget(w) => {
                        out.extend(&w.build);
                        out.extend(w.components.iter().map(|(_, e)| e));
                        out.extend(w.class_bind.as_deref());
                        out.extend(w.style_bind.as_ref().map(|b| &b.apply));
                        out.extend(w.text_bind.as_deref());
                        out.extend(w.props.iter().map(|p| &p.value));
                        out.extend(
                            w.events
                                .iter()
                                .flat_map(|e| e.handler.exprs().chain(&e.options)),
                        );
                        if let Some(pages) = &w.pages {
                            out.extend(pages.binds.as_ref());
                            go(&pages.nodes, out);
                        }
                        go(&w.children, out);
                    }
                    UiNode::Branches(b) => {
                        out.push(&b.select);
                        out.extend(b.binds.iter().flatten());
                        b.arms.iter().for_each(|arm| go(arm, out));
                    }
                    UiNode::Walk(w) => {
                        out.push(&w.count);
                        out.extend(&w.bind);
                        go(&w.body, out);
                    }
                    UiNode::ListWalk(w) => {
                        out.push(&w.owner);
                        out.extend(&w.bind);
                        go(&w.body, out);
                    }
                    UiNode::Compose(c) => out.extend(&c.args),
                    UiNode::NativeCompose(nc) => out.extend(nc.args.iter().map(|a| &a.value)),
                }
            }
        }
        let mut out = Vec::new();
        go(&self.nodes, &mut out);
        out
    }

    /// [`Self::exprs`], mutably.
    pub fn exprs_mut(&mut self) -> Vec<&mut Expr> {
        fn go<'a>(nodes: &'a mut [UiNode], out: &mut Vec<&'a mut Expr>) {
            for node in nodes {
                match node {
                    UiNode::Widget(w) => {
                        out.extend(&mut w.build);
                        out.extend(w.components.iter_mut().map(|(_, e)| e));
                        out.extend(w.class_bind.as_deref_mut());
                        out.extend(w.style_bind.as_mut().map(|b| &mut b.apply));
                        out.extend(w.text_bind.as_deref_mut());
                        out.extend(w.props.iter_mut().map(|p| &mut p.value));
                        out.extend(
                            w.events
                                .iter_mut()
                                .flat_map(|e| e.handler.exprs_mut().chain(&mut e.options)),
                        );
                        if let Some(pages) = &mut w.pages {
                            out.extend(pages.binds.as_mut());
                            go(&mut pages.nodes, out);
                        }
                        go(&mut w.children, out);
                    }
                    UiNode::Branches(b) => {
                        out.push(&mut b.select);
                        out.extend(b.binds.iter_mut().flatten());
                        b.arms.iter_mut().for_each(|arm| go(arm, out));
                    }
                    UiNode::Walk(w) => {
                        out.push(&mut w.count);
                        out.extend(&mut w.bind);
                        go(&mut w.body, out);
                    }
                    UiNode::ListWalk(w) => {
                        out.push(&mut w.owner);
                        out.extend(&mut w.bind);
                        go(&mut w.body, out);
                    }
                    UiNode::Compose(c) => out.extend(&mut c.args),
                    UiNode::NativeCompose(nc) => {
                        out.extend(nc.args.iter_mut().map(|a| &mut a.value))
                    }
                }
            }
        }
        let mut out = Vec::new();
        go(&mut self.nodes, &mut out);
        out
    }
}

/// A direct dependency reached from a deferred local insertion. The
/// default is a closed, zero-argument call evaluated only on commit.
#[derive(Clone, Debug)]
pub struct CommandRequirement {
    pub source: DefId,
    pub target: CompRef,
    pub default: Expr,
}

/// What a `commands!` call stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandOp {
    /// `despawn(entity)`.
    Despawn,
    /// `insert(entity, value)` of the `#[component]` struct.
    Insert(DefId),
    /// `remove::<C>(entity)` of the `#[component]` struct `C`.
    Remove(DefId),
    /// `emit(entity, value)` of the `#[event]` struct.
    Emit(DefId),
}

/// The entities a query visits: those with every `required` component (the
/// first drives the iteration) and none of the `excluded` ones.
#[derive(Clone, Debug)]
pub struct QueryFilter {
    pub required: Vec<QueryComponent>,
    pub excluded: Vec<QueryComponent>,
}

/// A use of a component in a query. Identity and borrow checks use only
/// `comp`, even when multiple parameters name it at distinct source sites.
#[derive(Clone, Copy, Debug)]
pub struct QueryComponent {
    pub comp: CompRef,
    pub span: Span,
}

/// A component a query names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompRef {
    /// A `#[component]` struct of the module.
    Local(DefId),
    /// A component a native API describes.
    Native(NativeComp),
}

/// A described component: its namespace, the ID of its
/// `CallableRef::ComponentNew` (the other callables are at
/// [`mirui_schema::api::ComponentDesc`] offsets from it) and its entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeComp {
    pub namespace: &'static str,
    pub id: u16,
    pub desc: &'static mirui_schema::api::ComponentDesc,
}

impl core::hash::Hash for NativeComp {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        self.namespace.hash(state);
        self.id.hash(state);
    }
}

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    /// `let pat = init else { diverge };`. Without `else`, `pat` is irrefutable.
    Let {
        pat: Pat,
        init: Option<Expr>,
        otherwise: Option<Box<Expr>>,
    },
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub pat: Pat,
    pub guard: Option<Expr>,
    pub body: Expr,
}

#[derive(Clone, Debug)]
pub struct Pat {
    pub kind: PatKind,
    pub ty: Ty,
    pub span: Span,
}

impl Pat {
    /// The locals the pattern binds, each once, in source order.
    pub fn bindings(&self) -> Vec<LocalId> {
        fn go(pat: &Pat, out: &mut Vec<LocalId>) {
            match &pat.kind {
                PatKind::Binding { local, sub, .. } => {
                    if !out.contains(local) {
                        out.push(*local);
                    }
                    if let Some(s) = sub {
                        go(s, out);
                    }
                }
                PatKind::Tuple(ps) | PatKind::Or(ps) => ps.iter().for_each(|p| go(p, out)),
                PatKind::Adt { fields, .. } => fields.iter().for_each(|(_, p)| go(p, out)),
                PatKind::LangVariant { value: Some(p), .. } | PatKind::Deref(p) => go(p, out),
                PatKind::Slice {
                    prefix,
                    rest,
                    suffix,
                } => prefix
                    .iter()
                    .chain(suffix)
                    .chain(rest.as_deref())
                    .for_each(|p| go(p, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        go(self, &mut out);
        out
    }
}

#[derive(Clone, Debug)]
pub enum PatKind {
    Wild,
    /// Bind the matched value (or a reference to it when `by_ref`).
    Binding {
        local: LocalId,
        by_ref: Option<bool>,
        sub: Option<Box<Pat>>,
    },
    Lit(Lit),
    Range {
        lo: Option<Lit>,
        hi: Option<Lit>,
        inclusive: bool,
    },
    Tuple(Vec<Pat>),
    /// Struct, tuple struct or enum variant with sub-patterns per field index.
    Adt {
        variant: u32,
        fields: Vec<(u32, Pat)>,
    },
    /// Variant of `Option` / `Result` (see [`ExprKind::LangVariant`]).
    LangVariant {
        variant: u32,
        value: Option<Box<Pat>>,
    },
    /// Match through a reference (`&pat`, or implicit for match ergonomics).
    Deref(Box<Pat>),
    /// `[a, b, rest @ .., z]` on arrays and slices.
    Slice {
        prefix: Vec<Pat>,
        rest: Option<Box<Pat>>,
        suffix: Vec<Pat>,
    },
    Or(Vec<Pat>),
}

/// Evaluated constant value.
#[derive(Clone, Debug, PartialEq)]
pub enum ConstValue {
    Unit,
    Bool(bool),
    Int(i128),
    Float(f64),
    Char(char),
    Str(String),
    Bytes(Vec<u8>),
    Tuple(Vec<ConstValue>),
    Array(Vec<ConstValue>),
    Adt {
        variant: u32,
        fields: Vec<ConstValue>,
    },
    /// `None` / `Some(v)` / `Ok(v)` / `Err(e)`.
    Lang {
        variant: u32,
        value: Option<Box<ConstValue>>,
    },
    /// Reference to another constant value (e.g. `&'static [T]` tables).
    Ref(Box<ConstValue>),
    FnPtr(FnId),
    /// Value of a described native type computed at compile time by its
    /// native implementation, as its VM slots.
    Native(Vec<mirui_schema::api::RawSlot>),
}

#[derive(Clone, Debug)]
pub struct FieldDef {
    pub name: String,
    pub ty: Ty,
}

#[derive(Clone, Debug)]
pub struct VariantDef {
    pub name: String,
    pub fields: Vec<FieldDef>,
    /// Value used by `as` casts.
    pub discriminant: i128,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdtKind {
    Struct,
    Enum,
}

#[derive(Clone, Debug)]
pub struct AdtDef {
    pub def: DefId,
    pub name: String,
    pub kind: AdtKind,
    /// A struct has exactly one variant.
    pub variants: Vec<VariantDef>,
    pub is_model: bool,
    /// `true` when this `#[model]` can have multiple live instances (an item
    /// of a `ModelList<M>` or an owned child of one), so its handles carry
    /// runtime `ModelSlot` identities and its methods take `self` as a slot.
    pub is_dynamic_model: bool,
    /// `#[model(watch(..))]` names in declaration order: a typed
    /// `{name}_revision()` reads watch `i` as a `u64` held after the
    /// declared fields.
    pub watches: Vec<String>,
    pub is_copy: bool,
}

#[derive(Clone, Debug)]
pub struct FnDef {
    pub def: DefId,
    /// `Self` type for trait default methods instantiated per implementing type.
    pub self_ty: Option<Ty>,
    /// Defined in the language prelude.
    pub prelude: bool,
    /// Readable path, e.g. `Counter::inc`.
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub body: Body,
    pub is_const: bool,
    /// Method of a `#[model]` struct.
    pub model: Option<DefId>,
    /// `pub` at module level or `pub` method.
    pub public: bool,
    /// A `#[system]`: its `&mut M` parameters of a `#[model]` struct are the
    /// model handles the scheduler installs.
    pub system: bool,
    /// A `#[compose]`: its value is the [`ExprKind::Ui`] tree it mounts,
    /// in a block after the `let` statements its body runs first when it
    /// has any, and its `&mut M` parameters are model handles, as for a
    /// system.
    pub compose: bool,
}

#[derive(Clone, Debug)]
pub struct ConstDef {
    pub def: DefId,
    pub name: String,
    pub ty: Ty,
    pub value: ConstValue,
    pub is_static: bool,
}

/// Which observed slot on a `#[model]` a `#[view]` watches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewWatchField {
    /// Index of an `#[observe]` declared field on the model struct.
    Field(u32),
    /// Index into `AdtDef::watches` (corresponding to `{name}_revision`).
    WatchRevision(u32),
}

/// One model field subscription declared by a `#[view]` parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewWatch {
    /// `Some(field_idx)` for `model!([optional] component.field, watch(..))`,
    /// `None` for a module-level `model!(M, watch(..))`.
    pub component_field: Option<u32>,
    pub optional: bool,
    pub model: DefId,
    pub field: ViewWatchField,
}

/// Lowered `#[view]` registration metadata for MRVM Section 20.
#[derive(Clone, Debug)]
pub struct ViewDef {
    pub def: DefId,
    pub func: FnId,
    pub name: String,
    pub component: DefId,
    pub priority: u8,
    pub layout_invalidation: bool,
    pub query_deps: Vec<QueryComponent>,
    pub watches: Vec<ViewWatch>,
}

/// Output of the front end: everything the code generator needs.
#[derive(Clone, Debug, Default)]
pub struct Program {
    pub adts: Vec<AdtDef>,
    pub fns: Vec<FnDef>,
    pub consts: Vec<ConstDef>,
    pub views: Vec<ViewDef>,
}

impl Program {
    pub fn adt(&self, def: DefId) -> Option<&AdtDef> {
        self.adts.iter().find(|a| a.def == def)
    }

    pub fn func(&self, id: FnId) -> &FnDef {
        &self.fns[id.0 as usize]
    }

    pub fn fn_ids(&self) -> impl Iterator<Item = FnId> + '_ {
        (0..self.fns.len() as u32).map(FnId)
    }

    pub fn konst(&self, def: DefId) -> Option<&ConstDef> {
        self.consts.iter().find(|c| c.def == def)
    }

    pub fn fn_by_name(&self, name: &str) -> Option<FnId> {
        self.fns
            .iter()
            .position(|f| f.name == name && !f.prelude)
            .map(|i| FnId(i as u32))
    }
}
