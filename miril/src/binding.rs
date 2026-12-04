//! Binding-role grammar and IR shared by `mirui-macros` and `mircc`.
//!
//! Role macros are syntax consumed by an enclosing attribute macro. They are
//! never emitted as standalone macro invocations.

use proc_macro2::Span;
use quote::ToTokens;
use std::collections::HashSet;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{ExprMacro, FnArg, Ident, Macro, Member, Pat, Type};

mod keyword {
    syn::custom_keyword!(optional);
}

const MAX_QUERY_ARITY: usize = crate::compose::MAX_QUERY_ARITY;
pub const MAX_FETCH_ARITY: usize = 8;
const MAX_ANIMATE_COMPONENTS: usize = MAX_QUERY_ARITY - 2;

/// One authored parameter after its role syntax has been normalized.
#[derive(Clone)]
pub struct BindingSpec {
    pub name: Ident,
    /// The complete authored role syntax and its diagnostic span.
    pub syntax: BindingSyntax,
    pub logical_type: LogicalType,
    pub source: BindingSource,
    pub access: BindingAccess,
    pub cardinality: BindingCardinality,
    /// Named Model getters observed by a View binding.
    pub watch_selectors: Vec<Ident>,
    /// Dirty policy applied when an observed value changes.
    pub invalidation: Option<BindingInvalidation>,
}

/// Original syntax retained separately from normalized binding semantics.
#[derive(Clone)]
pub enum BindingSyntax {
    TypeRole(syn::TypeMacro),
    ExprRole(syn::ExprMacro),
}

pub enum ComposeResourceExpression {
    Resource(Box<BindingSpec>),
    Gateway(ExprMacro),
}

impl BindingSyntax {
    pub fn span(&self) -> Span {
        match self {
            Self::TypeRole(role) => role.span(),
            Self::ExprRole(role) => role.span(),
        }
    }
}

/// The value type exposed to authored code.
///
/// Queries and intrinsic capabilities describe their value shape in
/// `BindingSource`, so they use `SourceDefined` instead of inventing a scalar
/// type here.
#[derive(Clone)]
pub enum LogicalType {
    Explicit(Box<Type>),
    SourceDefined,
}

/// Runtime domain from which a binding obtains its value.
#[derive(Clone)]
pub enum BindingSource {
    Model(ModelSource),
    Resource(ResourceSource),
    Component(ComponentSource),
    Query(QuerySpec),
    Event,
    Capability(BindingCapability),
}

// Parsed once per parameter; boxing would only complicate the consumers.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
pub enum ModelSource {
    Registered { ty: Type },
    ViewComponentField { field: Member },
}

#[derive(Clone)]
pub struct ResourceSource {
    pub ty: Type,
}

#[derive(Clone)]
pub struct ComponentSource {
    pub ty: Type,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingCapability {
    Commands,
    Entity,
    Paint,
    Motion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleKind {
    Model,
    Prop,
    Event,
    Res,
    Query,
    Commands,
    Component,
    Entity,
    Paint,
    Motion,
}

impl RoleKind {
    pub fn from_macro(role: &Macro) -> Option<Self> {
        let name = role.path.get_ident()?;
        Some(match name.to_string().as_str() {
            "model" => Self::Model,
            "prop" => Self::Prop,
            "event" => Self::Event,
            "res" => Self::Res,
            "query" => Self::Query,
            "commands" => Self::Commands,
            "component" => Self::Component,
            "entity" => Self::Entity,
            "paint" => Self::Paint,
            "motion" => Self::Motion,
            _ => return None,
        })
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Prop => "prop",
            Self::Event => "event",
            Self::Res => "res",
            Self::Query => "query",
            Self::Commands => "commands",
            Self::Component => "component",
            Self::Entity => "entity",
            Self::Paint => "paint",
            Self::Motion => "motion",
        }
    }
}

#[derive(Clone, Copy)]
pub struct RoleSet {
    roles: &'static [RoleKind],
}

pub const COMPONENT_FIELD_ROLES: RoleSet = RoleSet::new(&[RoleKind::Model]);
pub const COMPOSE_ROLES: RoleSet = RoleSet::new(&[RoleKind::Model, RoleKind::Prop]);
pub const NICHE_ROLES: RoleSet = RoleSet::new(&[RoleKind::Prop]);
pub const VIEW_ROLES: RoleSet = RoleSet::new(&[
    RoleKind::Component,
    RoleKind::Model,
    RoleKind::Res,
    RoleKind::Query,
    RoleKind::Entity,
    RoleKind::Paint,
]);
pub const SYSTEM_ROLES: RoleSet = RoleSet::new(&[
    RoleKind::Model,
    RoleKind::Res,
    RoleKind::Query,
    RoleKind::Commands,
]);
pub const EVENT_ROLES: RoleSet = RoleSet::new(&[
    RoleKind::Model,
    RoleKind::Event,
    RoleKind::Res,
    RoleKind::Query,
    RoleKind::Entity,
    RoleKind::Commands,
]);
pub const TIMER_ROLES: RoleSet =
    RoleSet::new(&[RoleKind::Model, RoleKind::Entity, RoleKind::Commands]);
pub const ANIMATE_ROLES: RoleSet = RoleSet::new(&[
    RoleKind::Model,
    RoleKind::Entity,
    RoleKind::Motion,
    RoleKind::Component,
    RoleKind::Commands,
]);

impl RoleSet {
    const fn new(roles: &'static [RoleKind]) -> Self {
        Self { roles }
    }

    pub fn classify(
        self,
        ty: &Type,
        context: &str,
    ) -> syn::Result<Option<(RoleKind, syn::TypeMacro)>> {
        let Type::Macro(type_role) = ty else {
            return Ok(None);
        };
        let Some(kind) = RoleKind::from_macro(&type_role.mac) else {
            return Ok(None);
        };
        self.require(kind, &type_role.mac, context)?;
        require_parentheses(&type_role.mac)?;
        Ok(Some((kind, type_role.clone())))
    }

    pub fn parse_required(
        self,
        ty: &Type,
        context: &str,
        subject: &str,
    ) -> syn::Result<(RoleKind, syn::TypeMacro)> {
        let Type::Macro(type_role) = ty else {
            return Err(syn::Error::new_spanned(
                ty,
                format!("{subject} must use {}", self.expected()),
            ));
        };
        let Some(kind) = RoleKind::from_macro(&type_role.mac) else {
            let path = type_role.mac.path.to_token_stream().to_string();
            return Err(syn::Error::new_spanned(
                &type_role.mac.path,
                format!(
                    "unknown binding role `{path}!` in `{context}`; expected {}",
                    self.expected()
                ),
            ));
        };
        self.require(kind, &type_role.mac, context)?;
        require_parentheses(&type_role.mac)?;
        Ok((kind, type_role.clone()))
    }

    fn require(self, kind: RoleKind, role: &Macro, context: &str) -> syn::Result<()> {
        if self.roles.contains(&kind) {
            return Ok(());
        }
        Err(syn::Error::new_spanned(
            &role.path,
            format!(
                "binding role `{}!` is not available in `{context}`; expected {}",
                kind.name(),
                self.expected()
            ),
        ))
    }

    fn expected(self) -> String {
        self.roles
            .iter()
            .map(|kind| format!("`{}!`", kind.name()))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingAccess {
    Read,
    Write,
    Command,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingCardinality {
    Required,
    Optional,
    Many,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingInvalidation {
    Visual,
    Layout,
}

/// Hierarchical query definition retained for typed-query lowering.
#[derive(Clone)]
pub struct QuerySpec {
    pub items: Vec<QueryItemSpec>,
    pub filters: Vec<QueryFilterSpec>,
    /// The first required component item, otherwise the first `with` filter.
    pub driver: QueryDriver,
}

#[derive(Clone)]
pub enum QueryItemSpec {
    Entity(Ident),
    Component {
        ty: Box<Type>,
        access: BindingAccess,
        cardinality: BindingCardinality,
    },
}

#[derive(Clone)]
pub struct QueryFilterSpec {
    pub kind: QueryFilterKind,
    pub ty: Type,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryFilterKind {
    With,
    Without,
}

/// Index into the matching query item or filter vector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryDriver {
    Item(usize),
    WithFilter(usize),
}

impl BindingSpec {
    pub fn parse_compose_resource_expression(
        expression: ExprMacro,
    ) -> syn::Result<Option<ComposeResourceExpression>> {
        if RoleKind::from_macro(&expression.mac) != Some(RoleKind::Res) {
            return Ok(None);
        }
        require_parentheses(&expression.mac)?;
        if expression.mac.tokens.is_empty() {
            return Ok(Some(ComposeResourceExpression::Gateway(expression)));
        }
        let parsed = expression.mac.parse_body::<ResourceRole>()?;
        let name = expression
            .mac
            .path
            .segments
            .last()
            .expect("a Compose resource role has a final segment")
            .ident
            .clone();
        Ok(Some(ComposeResourceExpression::Resource(Box::new(
            resource_binding(name, BindingSyntax::ExprRole(expression), parsed),
        ))))
    }

    pub fn parse_event_expression(expression: ExprMacro) -> syn::Result<Option<Self>> {
        if !is_event_commands(&expression.mac.path) {
            return Ok(None);
        }
        require_parentheses(&expression.mac)?;
        expression.mac.parse_body::<EmptyCommandsRole>()?;
        let syntax = BindingSyntax::ExprRole(expression.clone());
        let name = expression
            .mac
            .path
            .segments
            .last()
            .expect("an event role path has a final segment")
            .ident
            .clone();
        Ok(Some(Self {
            name,
            syntax,
            logical_type: LogicalType::SourceDefined,
            source: BindingSource::Capability(BindingCapability::Commands),
            access: BindingAccess::Command,
            cardinality: BindingCardinality::Required,
            watch_selectors: Vec::new(),
            invalidation: None,
        }))
    }

    /// Parse a direct `model!(...)` type role for authoring frontends that
    /// also accept ordinary Rust types.
    ///
    /// `Ok(None)` means the type is not a Model role. Context-specific
    /// frontends still decide whether registered and projected Model sources
    /// are legal in that position.
    pub fn parse_model_type_role(name: Ident, ty: &Type) -> syn::Result<Option<Self>> {
        let Type::Macro(type_role) = ty else {
            return Ok(None);
        };
        if RoleKind::from_macro(&type_role.mac) != Some(RoleKind::Model) {
            return Ok(None);
        }
        require_parentheses(&type_role.mac)?;
        parse_model_binding(name, type_role.clone()).map(Some)
    }

    /// Parse and validate the complete parameter list for one `#[animate]`.
    pub fn parse_animate_parameters(
        inputs: &Punctuated<FnArg, syn::Token![,]>,
    ) -> syn::Result<Vec<Self>> {
        let mut bindings = Vec::with_capacity(inputs.len());
        let mut names = HashSet::with_capacity(inputs.len());
        let mut component_types = HashSet::new();
        let mut component_count = 0usize;
        let mut entity_seen = false;
        let mut motion_seen = false;
        let mut commands_seen = false;

        for input in inputs {
            let binding = Self::parse_animate_parameter(input)?;
            if !names.insert(binding.name.to_string()) {
                return Err(syn::Error::new(
                    binding.name.span(),
                    format!(
                        "animate binding `{}` is declared more than once",
                        binding.name
                    ),
                ));
            }
            match &binding.source {
                BindingSource::Component(component) => {
                    if component_count == MAX_ANIMATE_COMPONENTS {
                        return Err(syn::Error::new(
                            binding.syntax.span(),
                            format!(
                                "`#[animate]` supports at most {MAX_ANIMATE_COMPONENTS} component parameters",
                            ),
                        ));
                    }
                    component_count += 1;
                    let key = component.ty.to_token_stream().to_string();
                    if !component_types.insert(key) {
                        return Err(syn::Error::new_spanned(
                            &component.ty,
                            "an animated entity component can only be bound once",
                        ));
                    }
                }
                BindingSource::Capability(capability) => {
                    let (seen, role) = match capability {
                        BindingCapability::Entity => (&mut entity_seen, "entity"),
                        BindingCapability::Motion => (&mut motion_seen, "motion"),
                        BindingCapability::Commands => (&mut commands_seen, "commands"),
                        _ => {
                            return Err(syn::Error::new(
                                binding.syntax.span(),
                                "binding capability is not available in `#[animate]`",
                            ));
                        }
                    };
                    if core::mem::replace(seen, true) {
                        return Err(syn::Error::new(
                            binding.syntax.span(),
                            format!("`#[animate]` accepts at most one `{role}!()` parameter"),
                        ));
                    }
                }
                _ => {}
            }
            bindings.push(binding);
        }
        Ok(bindings)
    }

    fn parse_animate_parameter(input: &FnArg) -> syn::Result<Self> {
        let FnArg::Typed(parameter) = input else {
            return Err(syn::Error::new_spanned(
                input,
                "animations cannot have a receiver; use a named binding parameter",
            ));
        };
        if let Some(attribute) = parameter.attrs.first() {
            return Err(syn::Error::new_spanned(
                attribute,
                "animate binding parameters do not accept attributes",
            ));
        }
        let Pat::Ident(pattern) = &*parameter.pat else {
            return Err(syn::Error::new_spanned(
                &parameter.pat,
                "animate binding parameters must use a plain identifier",
            ));
        };
        if pattern.by_ref.is_some() || pattern.mutability.is_some() || pattern.subpat.is_some() {
            return Err(syn::Error::new_spanned(
                &parameter.pat,
                "animate binding parameters must use a plain identifier",
            ));
        }
        let (role, type_role) =
            ANIMATE_ROLES.parse_required(&parameter.ty, "#[animate]", "animate parameters")?;
        let name = pattern.ident.clone();
        match role {
            RoleKind::Model => {
                let binding = parse_model_binding(name, type_role)?;
                if !matches!(
                    &binding.source,
                    BindingSource::Model(ModelSource::Registered { .. })
                ) || binding.cardinality != BindingCardinality::Required
                {
                    return Err(syn::Error::new(
                        binding.syntax.span(),
                        "Animate Model bindings capture registered instances; use `model!(T)`",
                    ));
                }
                Ok(binding)
            }
            RoleKind::Component => parse_animate_component(name, type_role),
            RoleKind::Entity => {
                parse_animate_capability(name, type_role, BindingCapability::Entity)
            }
            RoleKind::Motion => {
                parse_animate_capability(name, type_role, BindingCapability::Motion)
            }
            RoleKind::Commands => {
                parse_animate_capability(name, type_role, BindingCapability::Commands)
            }
            _ => unreachable!("RoleSet admitted an unsupported animate role"),
        }
    }

    /// Parse and validate the complete parameter list for one `#[system]`.
    ///
    /// Syntax and context validation happen here. Rust type checking validates
    /// component/model traits, scheduler registration validates aliases after
    /// type normalization, and callback preparation handles missing required
    /// resources.
    pub fn parse_system_parameters(
        inputs: &Punctuated<FnArg, syn::Token![,]>,
    ) -> syn::Result<Vec<Self>> {
        let mut bindings = Vec::with_capacity(inputs.len());
        let mut names = HashSet::with_capacity(inputs.len());
        let mut fetch_count = 0usize;
        let mut commands_seen = false;

        for input in inputs {
            let binding = Self::parse_system_parameter(input)?;
            if !names.insert(binding.name.to_string()) {
                return Err(syn::Error::new(
                    binding.name.span(),
                    format!(
                        "system binding `{}` is declared more than once",
                        binding.name
                    ),
                ));
            }
            match &binding.source {
                BindingSource::Resource(_) | BindingSource::Query(_) => {
                    if fetch_count == MAX_FETCH_ARITY {
                        return Err(syn::Error::new(
                            binding.syntax.span(),
                            format!(
                                "`#[system]` supports at most {MAX_FETCH_ARITY} resource/query parameters",
                            ),
                        ));
                    }
                    fetch_count += 1;
                }
                BindingSource::Capability(BindingCapability::Commands) => {
                    if commands_seen {
                        return Err(syn::Error::new(
                            binding.syntax.span(),
                            "`#[system]` accepts at most one `commands!()` parameter",
                        ));
                    }
                    commands_seen = true;
                }
                _ => {}
            }
            bindings.push(binding);
        }
        Ok(bindings)
    }

    /// Parse one parameter from the frozen `#[system]` role grammar.
    pub fn parse_system_parameter(input: &FnArg) -> syn::Result<Self> {
        let FnArg::Typed(parameter) = input else {
            return Err(syn::Error::new_spanned(
                input,
                "systems cannot have a receiver; use a named binding parameter",
            ));
        };
        if let Some(attribute) = parameter.attrs.first() {
            return Err(syn::Error::new_spanned(
                attribute,
                "system binding parameters do not accept attributes",
            ));
        }
        let Pat::Ident(pattern) = &*parameter.pat else {
            return Err(syn::Error::new_spanned(
                &parameter.pat,
                "system binding parameters must use a plain identifier",
            ));
        };
        if pattern.by_ref.is_some() || pattern.mutability.is_some() || pattern.subpat.is_some() {
            return Err(syn::Error::new_spanned(
                &parameter.pat,
                "system binding parameters must use a plain identifier",
            ));
        }

        let (role, type_role) =
            SYSTEM_ROLES.parse_required(&parameter.ty, "#[system]", "system parameters")?;

        let name = pattern.ident.clone();
        match role {
            RoleKind::Model => parse_system_model(name, type_role),
            RoleKind::Res => parse_resource_role(name, type_role),
            RoleKind::Query => parse_query_role(name, type_role),
            RoleKind::Commands => parse_system_commands(name, type_role),
            _ => unreachable!("RoleSet admitted an unsupported system role"),
        }
    }

    /// Parse and validate the complete parameter list for one `#[timer]`.
    pub fn parse_timer_parameters(
        inputs: &Punctuated<FnArg, syn::Token![,]>,
    ) -> syn::Result<Vec<BindingSpec>> {
        let mut bindings = Vec::with_capacity(inputs.len());
        let mut names = HashSet::with_capacity(inputs.len());
        let mut entity_seen = false;
        let mut commands_seen = false;

        for input in inputs {
            let binding = parse_timer_parameter(input)?;
            if !names.insert(binding.name.to_string()) {
                return Err(syn::Error::new(
                    binding.name.span(),
                    format!(
                        "timer binding `{}` is declared more than once",
                        binding.name
                    ),
                ));
            }
            match &binding.source {
                BindingSource::Capability(BindingCapability::Entity) => {
                    if entity_seen {
                        return Err(syn::Error::new(
                            binding.syntax.span(),
                            "`#[timer]` accepts at most one `entity!()` parameter",
                        ));
                    }
                    entity_seen = true;
                }
                BindingSource::Capability(BindingCapability::Commands) => {
                    if commands_seen {
                        return Err(syn::Error::new(
                            binding.syntax.span(),
                            "`#[timer]` accepts at most one `commands!()` parameter",
                        ));
                    }
                    commands_seen = true;
                }
                _ => {}
            }
            bindings.push(binding);
        }
        Ok(bindings)
    }

    pub fn parse_event_parameter(name: Ident, ty: &Type) -> syn::Result<Option<Self>> {
        let Some((role, type_role)) = EVENT_ROLES.classify(ty, "#[event]")? else {
            return Ok(None);
        };
        let binding = match role {
            RoleKind::Model => {
                let binding = parse_model_binding(name, type_role)?;
                if !matches!(
                    binding.source,
                    BindingSource::Model(ModelSource::Registered { .. })
                ) || binding.cardinality != BindingCardinality::Required
                {
                    return Err(syn::Error::new(
                        binding.syntax.span(),
                        "event model bindings use `model!(T)`",
                    ));
                }
                binding
            }
            RoleKind::Event => {
                let ty = type_role.mac.parse_body::<Type>()?;
                BindingSpec {
                    name,
                    syntax: BindingSyntax::TypeRole(type_role),
                    logical_type: LogicalType::Explicit(Box::new(ty)),
                    source: BindingSource::Event,
                    access: BindingAccess::Read,
                    cardinality: BindingCardinality::Required,
                    watch_selectors: Vec::new(),
                    invalidation: None,
                }
            }
            RoleKind::Res => parse_resource_role(name, type_role)?,
            RoleKind::Query => parse_query_role(name, type_role)?,
            RoleKind::Entity => {
                parse_animate_capability(name, type_role, BindingCapability::Entity)?
            }
            RoleKind::Commands => parse_system_commands(name, type_role)?,
            _ => unreachable!("RoleSet admitted an unsupported event role"),
        };
        Ok(Some(binding))
    }
}

fn parse_timer_parameter(input: &FnArg) -> syn::Result<BindingSpec> {
    let FnArg::Typed(parameter) = input else {
        return Err(syn::Error::new_spanned(
            input,
            "timers cannot have a receiver; use a named binding parameter",
        ));
    };
    if let Some(attribute) = parameter.attrs.first() {
        return Err(syn::Error::new_spanned(
            attribute,
            "timer binding parameters do not accept attributes",
        ));
    }
    let Pat::Ident(pattern) = &*parameter.pat else {
        return Err(syn::Error::new_spanned(
            &parameter.pat,
            "timer binding parameters must use a plain identifier",
        ));
    };
    if pattern.by_ref.is_some() || pattern.mutability.is_some() || pattern.subpat.is_some() {
        return Err(syn::Error::new_spanned(
            &parameter.pat,
            "timer binding parameters must use a plain identifier",
        ));
    }
    let (role, type_role) =
        TIMER_ROLES.parse_required(&parameter.ty, "#[timer]", "timer parameters")?;
    let name = pattern.ident.clone();

    match role {
        RoleKind::Model => {
            let Some(binding) = BindingSpec::parse_model_type_role(name, &parameter.ty)? else {
                unreachable!("the role path was checked above")
            };
            if !matches!(
                &binding.source,
                BindingSource::Model(ModelSource::Registered { .. })
            ) || binding.cardinality != BindingCardinality::Required
            {
                return Err(syn::Error::new(
                    binding.syntax.span(),
                    "timer Model bindings are required registered instances; use `model!(T)`",
                ));
            }
            Ok(binding)
        }
        RoleKind::Entity => parse_timer_capability(name, type_role, BindingCapability::Entity),
        RoleKind::Commands => parse_timer_capability(name, type_role, BindingCapability::Commands),
        _ => unreachable!("RoleSet admitted an unsupported timer role"),
    }
}

fn parse_timer_capability(
    name: Ident,
    type_role: syn::TypeMacro,
    capability: BindingCapability,
) -> syn::Result<BindingSpec> {
    type_role.mac.parse_body::<EmptyTimerRole>()?;
    Ok(BindingSpec {
        name,
        syntax: BindingSyntax::TypeRole(type_role),
        logical_type: LogicalType::SourceDefined,
        source: BindingSource::Capability(capability),
        access: if capability == BindingCapability::Commands {
            BindingAccess::Command
        } else {
            BindingAccess::Read
        },
        cardinality: BindingCardinality::Required,
        watch_selectors: Vec::new(),
        invalidation: None,
    })
}

struct EmptyTimerRole;

impl Parse for EmptyTimerRole {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.is_empty() {
            Ok(Self)
        } else {
            Err(input.error("timer capability roles do not accept arguments"))
        }
    }
}

pub fn is_event_commands(path: &syn::Path) -> bool {
    let segments = path.segments.iter().collect::<Vec<_>>();
    let name = match segments.as_slice() {
        [name] => &name.ident,
        [root, name] if root.ident == "mirui" || root.ident == "crate" => &name.ident,
        _ => return false,
    };
    name == "commands"
}

pub fn parse_system_model(name: Ident, type_role: syn::TypeMacro) -> syn::Result<BindingSpec> {
    let binding = parse_model_binding(name, type_role)?;
    if !matches!(
        &binding.source,
        BindingSource::Model(ModelSource::Registered { .. })
    ) || binding.cardinality != BindingCardinality::Required
    {
        return Err(syn::Error::new(
            binding.syntax.span(),
            "system model bindings are required registered instances; use `model!(T)`",
        ));
    }
    Ok(binding)
}

pub fn parse_model_binding(name: Ident, type_role: syn::TypeMacro) -> syn::Result<BindingSpec> {
    let parsed = type_role.mac.parse_body::<ModelRole>()?;
    let syntax = BindingSyntax::TypeRole(type_role);
    Ok(match parsed {
        ModelRole::Declared { ty, cardinality } => BindingSpec {
            name,
            syntax,
            logical_type: LogicalType::Explicit(Box::new(ty.clone())),
            source: BindingSource::Model(ModelSource::Registered { ty }),
            access: BindingAccess::Read,
            cardinality,
            watch_selectors: Vec::new(),
            invalidation: None,
        },
        ModelRole::ViewComponentField {
            field,
            cardinality,
            watch_selectors,
        } => BindingSpec {
            name,
            syntax,
            logical_type: LogicalType::SourceDefined,
            source: BindingSource::Model(ModelSource::ViewComponentField { field }),
            access: BindingAccess::Read,
            cardinality,
            watch_selectors,
            invalidation: None,
        },
    })
}

pub struct AnimateComponentRole {
    pub ty: Type,
    pub access: BindingAccess,
}

impl Parse for AnimateComponentRole {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.is_empty() {
            return Err(input.error("`component!` expects a component type"));
        }
        if input.peek(keyword::optional) {
            let optional = input.parse::<keyword::optional>()?;
            return Err(syn::Error::new(
                optional.span(),
                "`#[animate]` component bindings are required",
            ));
        }
        let access = if input.peek(syn::Token![mut]) {
            input.parse::<syn::Token![mut]>()?;
            BindingAccess::Write
        } else {
            BindingAccess::Read
        };
        let ty = input.parse::<Type>()?;
        reject_primitive_component_type(&ty)?;
        if !input.is_empty() {
            return Err(input.error("`component!` expects exactly one component type"));
        }
        Ok(Self { ty, access })
    }
}

pub fn reject_primitive_component_type(ty: &Type) -> syn::Result<()> {
    let Type::Path(path) = ty else {
        return Ok(());
    };
    if path.qself.is_some() || path.path.segments.len() != 1 {
        return Ok(());
    }
    let segment = &path.path.segments[0];
    let primitive = matches!(
        segment.ident.to_string().as_str(),
        "bool"
            | "char"
            | "str"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "f32"
            | "f64"
    );
    if primitive && segment.arguments.is_empty() {
        return Err(syn::Error::new_spanned(
            ty,
            format!(
                "`{}` is a primitive type and cannot be used as an animated component",
                segment.ident
            ),
        ));
    }
    Ok(())
}

pub fn parse_animate_component(name: Ident, type_role: syn::TypeMacro) -> syn::Result<BindingSpec> {
    let parsed = type_role.mac.parse_body::<AnimateComponentRole>()?;
    Ok(BindingSpec {
        name,
        syntax: BindingSyntax::TypeRole(type_role),
        logical_type: LogicalType::Explicit(Box::new(parsed.ty.clone())),
        source: BindingSource::Component(ComponentSource { ty: parsed.ty }),
        access: parsed.access,
        cardinality: BindingCardinality::Required,
        watch_selectors: Vec::new(),
        invalidation: None,
    })
}

pub fn parse_animate_capability(
    name: Ident,
    type_role: syn::TypeMacro,
    capability: BindingCapability,
) -> syn::Result<BindingSpec> {
    if !type_role.mac.tokens.is_empty() {
        return Err(syn::Error::new_spanned(
            &type_role.mac.tokens,
            format!(
                "`{}!()` does not accept arguments",
                capability_name(capability)
            ),
        ));
    }
    let access = if capability == BindingCapability::Commands {
        BindingAccess::Command
    } else {
        BindingAccess::Read
    };
    Ok(BindingSpec {
        name,
        syntax: BindingSyntax::TypeRole(type_role),
        logical_type: LogicalType::SourceDefined,
        source: BindingSource::Capability(capability),
        access,
        cardinality: BindingCardinality::Required,
        watch_selectors: Vec::new(),
        invalidation: None,
    })
}

pub fn capability_name(capability: BindingCapability) -> &'static str {
    match capability {
        BindingCapability::Commands => "commands",
        BindingCapability::Entity => "entity",
        BindingCapability::Paint => "paint",
        BindingCapability::Motion => "motion",
    }
}

pub fn parse_resource_role(name: Ident, type_role: syn::TypeMacro) -> syn::Result<BindingSpec> {
    let parsed = type_role.mac.parse_body::<ResourceRole>()?;
    Ok(resource_binding(
        name,
        BindingSyntax::TypeRole(type_role),
        parsed,
    ))
}

pub fn resource_binding(name: Ident, syntax: BindingSyntax, parsed: ResourceRole) -> BindingSpec {
    BindingSpec {
        name,
        syntax,
        logical_type: LogicalType::Explicit(Box::new(parsed.ty.clone())),
        source: BindingSource::Resource(ResourceSource { ty: parsed.ty }),
        access: parsed.access,
        cardinality: parsed.cardinality,
        watch_selectors: Vec::new(),
        invalidation: None,
    }
}

pub fn parse_query_role(name: Ident, type_role: syn::TypeMacro) -> syn::Result<BindingSpec> {
    let query = type_role.mac.parse_body::<QuerySpec>()?;
    let access = if query.items.iter().any(|item| {
        matches!(
            item,
            QueryItemSpec::Component {
                access: BindingAccess::Write,
                ..
            }
        )
    }) {
        BindingAccess::Write
    } else {
        BindingAccess::Read
    };
    Ok(BindingSpec {
        name,
        syntax: BindingSyntax::TypeRole(type_role),
        logical_type: LogicalType::SourceDefined,
        source: BindingSource::Query(query),
        access,
        cardinality: BindingCardinality::Many,
        watch_selectors: Vec::new(),
        invalidation: None,
    })
}

pub fn parse_system_commands(name: Ident, type_role: syn::TypeMacro) -> syn::Result<BindingSpec> {
    type_role.mac.parse_body::<EmptyCommandsRole>()?;
    Ok(BindingSpec {
        name,
        syntax: BindingSyntax::TypeRole(type_role),
        logical_type: LogicalType::SourceDefined,
        source: BindingSource::Capability(BindingCapability::Commands),
        access: BindingAccess::Command,
        cardinality: BindingCardinality::Required,
        watch_selectors: Vec::new(),
        invalidation: None,
    })
}

pub fn require_parentheses(role: &Macro) -> syn::Result<()> {
    if matches!(role.delimiter, syn::MacroDelimiter::Paren(_)) {
        return Ok(());
    }
    Err(syn::Error::new(
        role.delimiter.span().open(),
        "binding roles use parentheses, for example `res!(Time)`",
    ))
}

// Parsed once per parameter; boxing would only complicate the consumers.
#[allow(clippy::large_enum_variant)]
pub enum ModelRole {
    Declared {
        ty: Type,
        cardinality: BindingCardinality,
    },
    ViewComponentField {
        field: Member,
        cardinality: BindingCardinality,
        watch_selectors: Vec<Ident>,
    },
}

impl Parse for ModelRole {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.is_empty() {
            return Err(input.error("`model!` expects a model type or component field projection"));
        }
        if input.peek(keyword::optional) {
            input.parse::<keyword::optional>()?;
            if input.peek(syn::Token![mut]) {
                let mutable = input.parse::<syn::Token![mut]>()?;
                return Err(syn::Error::new(
                    mutable.span,
                    "optional mutable model bindings are not supported",
                ));
            }
            if is_projection(input) {
                return parse_model_projection(input, BindingCardinality::Optional);
            }
            let ty = input.parse::<Type>()?;
            if !input.is_empty() {
                return Err(input.error("`model!` expects exactly one model type"));
            }
            return Ok(Self::Declared {
                ty,
                cardinality: BindingCardinality::Optional,
            });
        }

        if is_projection(input) {
            return parse_model_projection(input, BindingCardinality::Required);
        }

        let ty = input.parse::<Type>()?;
        if !input.is_empty() {
            return Err(input.error("`model!` expects exactly one model type"));
        }
        Ok(Self::Declared {
            ty,
            cardinality: BindingCardinality::Required,
        })
    }
}

pub fn is_projection(input: ParseStream<'_>) -> bool {
    let projection = input.fork();
    projection.parse::<Ident>().is_ok() && projection.peek(syn::Token![.])
}

pub fn parse_model_projection(
    input: ParseStream<'_>,
    cardinality: BindingCardinality,
) -> syn::Result<ModelRole> {
    let binding = input.parse::<Ident>()?;
    if binding != "component" {
        return Err(syn::Error::new(
            binding.span(),
            "`model!` field projections use the reserved source `component.field`",
        ));
    }
    input.parse::<syn::Token![.]>()?;
    let field = Member::Named(input.parse::<Ident>()?);
    let mut watch_selectors = Vec::new();
    if input.peek(syn::Token![,]) {
        input.parse::<syn::Token![,]>()?;
        let watch = input.parse::<Ident>()?;
        if watch != "watch" {
            return Err(syn::Error::new(
                watch.span(),
                "model field projections only accept `watch(...)` after the field",
            ));
        }
        let content;
        syn::parenthesized!(content in input);
        let selectors = content.parse_terminated(Ident::parse, syn::Token![,])?;
        if selectors.is_empty() {
            return Err(content.error("`watch(...)` requires at least one getter"));
        }
        for selector in selectors {
            if watch_selectors.iter().any(|current| current == &selector) {
                return Err(syn::Error::new(selector.span(), "duplicate watch selector"));
            }
            watch_selectors.push(selector);
        }
    }
    if !input.is_empty() {
        return Err(input.error("unexpected tokens after model field projection"));
    }
    Ok(ModelRole::ViewComponentField {
        field,
        cardinality,
        watch_selectors,
    })
}

pub struct EmptyCommandsRole;

impl Parse for EmptyCommandsRole {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.is_empty() {
            Ok(Self)
        } else {
            Err(input.error("`commands!` does not accept arguments; use `commands!()`"))
        }
    }
}

pub struct ResourceRole {
    pub ty: Type,
    pub access: BindingAccess,
    pub cardinality: BindingCardinality,
}

impl Parse for ResourceRole {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.is_empty() {
            return Err(input.error("`res!` expects a resource type"));
        }
        let (access, cardinality) = if input.peek(keyword::optional) {
            input.parse::<keyword::optional>()?;
            if input.peek(syn::Token![mut]) {
                let mutable = input.parse::<syn::Token![mut]>()?;
                return Err(syn::Error::new(
                    mutable.span,
                    "optional mutable resources are not supported; use `res!(optional T)` or `res!(mut T)`",
                ));
            }
            (BindingAccess::Read, BindingCardinality::Optional)
        } else if input.peek(syn::Token![mut]) {
            let mutable = input.parse::<syn::Token![mut]>()?;
            if input.peek(keyword::optional) {
                return Err(syn::Error::new(
                    mutable.span,
                    "optional mutable resources are not supported; use `res!(optional T)` or `res!(mut T)`",
                ));
            }
            (BindingAccess::Write, BindingCardinality::Required)
        } else {
            (BindingAccess::Read, BindingCardinality::Required)
        };
        let ty = input.parse::<Type>()?;
        if !input.is_empty() {
            return Err(input.error("`res!` expects exactly one resource type"));
        }
        Ok(Self {
            ty,
            access,
            cardinality,
        })
    }
}

impl Parse for QuerySpec {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let ir = input.parse::<crate::compose::QueryIr>()?;
        let items = ir
            .items
            .into_iter()
            .map(|item| match item {
                crate::compose::QueryItemIr::Entity(entity) => QueryItemSpec::Entity(entity),
                crate::compose::QueryItemIr::Component {
                    ty,
                    mutable,
                    optional,
                } => QueryItemSpec::Component {
                    ty,
                    access: if mutable {
                        BindingAccess::Write
                    } else {
                        BindingAccess::Read
                    },
                    cardinality: if optional {
                        BindingCardinality::Optional
                    } else {
                        BindingCardinality::Required
                    },
                },
            })
            .collect();
        let filters = ir
            .filters
            .into_iter()
            .map(|filter| QueryFilterSpec {
                kind: match filter.kind {
                    crate::compose::QueryFilterKind::With => QueryFilterKind::With,
                    crate::compose::QueryFilterKind::Without => QueryFilterKind::Without,
                },
                ty: filter.ty,
            })
            .collect();
        let driver = match ir.driver {
            crate::compose::QueryDriver::Item(index) => QueryDriver::Item(index),
            crate::compose::QueryDriver::WithFilter(index) => QueryDriver::WithFilter(index),
        };
        Ok(Self {
            items,
            filters,
            driver,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parameters(source: &str) -> Punctuated<FnArg, syn::Token![,]> {
        syn::parse_str::<syn::ItemFn>(&format!("fn system({source}) {{}}"))
            .unwrap_or_else(|error| panic!("invalid test parameters `{source}`: {error}"))
            .sig
            .inputs
    }

    fn parameter(source: &str) -> FnArg {
        parameters(source).into_iter().next().unwrap()
    }

    fn parse(source: &str) -> BindingSpec {
        BindingSpec::parse_system_parameter(&parameter(source))
            .unwrap_or_else(|error| panic!("failed to parse `{source}`: {error}"))
    }

    fn animate(source: &str) -> Vec<BindingSpec> {
        BindingSpec::parse_animate_parameters(&parameters(source))
            .unwrap_or_else(|error| panic!("failed to parse animate bindings `{source}`: {error}"))
    }

    fn animate_error(source: &str) -> String {
        match BindingSpec::parse_animate_parameters(&parameters(source)) {
            Ok(_) => panic!("expected animate bindings `{source}` to fail"),
            Err(error) => error.to_string(),
        }
    }

    fn diagnostic(source: &str) -> syn::Error {
        match BindingSpec::parse_system_parameter(&parameter(source)) {
            Ok(_) => panic!("expected `{source}` to fail"),
            Err(error) => error,
        }
    }

    fn error(source: &str) -> String {
        diagnostic(source).to_string()
    }

    fn tokens<T: ToTokens>(value: &T) -> String {
        value.to_token_stream().to_string()
    }

    fn syntax_tokens(syntax: &BindingSyntax) -> String {
        match syntax {
            BindingSyntax::TypeRole(role) => tokens(role),
            BindingSyntax::ExprRole(role) => tokens(role),
        }
    }

    fn compose_resource(source: &str) -> syn::Result<Option<ComposeResourceExpression>> {
        let syn::Expr::Macro(expression) = syn::parse_str::<syn::Expr>(source)? else {
            panic!("expected resource role expression");
        };
        BindingSpec::parse_compose_resource_expression(expression)
    }

    #[test]
    fn compose_resource_expressions_share_parameter_resource_ir() {
        for role in ["res!(Time)", "res!(optional Time)", "res!(mut Time)"] {
            let parameter = parse(&format!("value: {role}"));
            let Some(ComposeResourceExpression::Resource(expression)) =
                compose_resource(role).unwrap()
            else {
                panic!("expected typed Compose resource");
            };
            let (BindingSource::Resource(parameter_source), BindingSource::Resource(source)) =
                (&parameter.source, &expression.source)
            else {
                panic!("expected common resource sources");
            };
            assert_eq!(tokens(&parameter_source.ty), tokens(&source.ty));
            assert_eq!(parameter.access, expression.access);
            assert_eq!(parameter.cardinality, expression.cardinality);
            assert!(matches!(&expression.syntax, BindingSyntax::ExprRole(_)));
            assert_eq!(syntax_tokens(&expression.syntax), role.replace('!', " ! "));
            assert!(matches!(
                &expression.logical_type,
                LogicalType::Explicit(ty) if tokens(ty) == "Time"
            ));
        }
    }

    #[test]
    fn empty_compose_resource_is_a_gateway_not_a_parameter_role() {
        let Some(ComposeResourceExpression::Gateway(expression)) =
            compose_resource("res!()").unwrap()
        else {
            panic!("expected empty Compose resource gateway");
        };
        assert_eq!(tokens(&expression), "res ! ()");
        assert!(error("value: res!()").contains("expects a resource type"));
    }

    #[test]
    fn compose_resource_expression_validation_uses_existing_resource_grammar() {
        for role in [
            "res!(optional mut Time)",
            "res!(mut optional Time)",
            "res!(Time, Other)",
        ] {
            let expression_error = match compose_resource(role) {
                Err(error) => error.to_string(),
                Ok(_) => panic!("expected malformed Compose resource to fail"),
            };
            assert_eq!(expression_error, error(&format!("value: {role}")));
        }
        assert!(compose_resource("res![Time]").is_err());
        assert!(compose_resource("res!{}").is_err());
        assert!(compose_resource("foreign::res!(Time)").unwrap().is_none());
    }

    #[test]
    fn parses_all_system_roles_into_shared_ir() {
        let model = parse("game: model!(GameModel)");
        assert_eq!(model.name, "game");
        assert!(matches!(
            &model.source,
            BindingSource::Model(ModelSource::Registered { ty }) if tokens(ty) == "GameModel"
        ));
        assert!(matches!(
            model.logical_type,
            LogicalType::Explicit(ref ty) if tokens(ty) == "GameModel"
        ));
        assert_eq!(model.access, BindingAccess::Read);
        assert_eq!(model.cardinality, BindingCardinality::Required);
        assert_eq!(syntax_tokens(&model.syntax), "model ! (GameModel)");
        assert!(model.watch_selectors.is_empty());
        assert_eq!(model.invalidation, None);

        let read = parse("time: res!(Time)");
        assert!(matches!(
            &read.source,
            BindingSource::Resource(ResourceSource { ty }) if tokens(ty) == "Time"
        ));
        assert_eq!(read.access, BindingAccess::Read);
        assert_eq!(read.cardinality, BindingCardinality::Required);

        let write = parse("settings: res!(mut Settings)");
        assert_eq!(write.access, BindingAccess::Write);
        assert_eq!(write.cardinality, BindingCardinality::Required);

        let optional = parse("metrics: res!(optional Metrics)");
        assert_eq!(optional.access, BindingAccess::Read);
        assert_eq!(optional.cardinality, BindingCardinality::Optional);

        let commands = parse("commands: commands!()");
        assert!(matches!(
            commands.source,
            BindingSource::Capability(BindingCapability::Commands)
        ));
        assert!(matches!(commands.logical_type, LogicalType::SourceDefined));
        assert_eq!(commands.access, BindingAccess::Command);
    }

    #[test]
    fn parses_all_animate_roles_into_shared_ir() {
        let bindings = animate(
            "game: model!(Game), entity: entity!(), value: motion!(), style: component!(mut Style), marker: component!(Marker), commands: commands!()",
        );
        assert!(matches!(
            bindings[0].source,
            BindingSource::Model(ModelSource::Registered { .. })
        ));
        assert!(matches!(
            bindings[1].source,
            BindingSource::Capability(BindingCapability::Entity)
        ));
        assert!(matches!(
            bindings[2].source,
            BindingSource::Capability(BindingCapability::Motion)
        ));
        assert!(matches!(bindings[3].source, BindingSource::Component(_)));
        assert_eq!(bindings[3].access, BindingAccess::Write);
        assert!(matches!(bindings[4].source, BindingSource::Component(_)));
        assert_eq!(bindings[4].access, BindingAccess::Read);
        assert!(matches!(
            bindings[5].source,
            BindingSource::Capability(BindingCapability::Commands)
        ));
    }

    #[test]
    fn animate_roles_reject_ambiguous_or_unsupported_access() {
        assert!(
            animate_error("first: motion!(), second: motion!()")
                .contains("at most one `motion!()`")
        );
        assert!(
            animate_error("first: component!(Style), second: component!(Style)")
                .contains("can only be bound once")
        );
        assert!(
            animate_error("style: component!(optional Style)")
                .contains("component bindings are required")
        );
        assert!(animate_error("game: model!(optional Game)").contains("use `model!(T)`"));
        assert!(animate_error("time: res!(Time)").contains("not available in `#[animate]`"));
    }

    #[test]
    fn model_ir_preserves_projection_watches_and_invalidation_separately() {
        let ty =
            syn::parse_str::<Type>("model!(component.game, watch(positions, selection))").unwrap();
        let Type::Macro(type_role) = ty else {
            panic!("expected role macro");
        };
        let mut binding =
            parse_model_binding(Ident::new("game", Span::call_site()), type_role).unwrap();
        binding.invalidation = Some(BindingInvalidation::Layout);

        assert!(matches!(binding.logical_type, LogicalType::SourceDefined));
        assert!(matches!(
            &binding.source,
            BindingSource::Model(ModelSource::ViewComponentField {
                field: Member::Named(field),
            }) if field == "game"
        ));
        assert_eq!(
            binding
                .watch_selectors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["positions", "selection"]
        );
        assert_eq!(binding.invalidation, Some(BindingInvalidation::Layout));
    }

    #[test]
    fn parses_query_items_filters_and_driver() {
        let binding = parse(
            "bars: query!(Entity, Transform, mut BouncingBar, optional Velocity; with Active; without Hidden;)",
        );
        assert_eq!(binding.access, BindingAccess::Write);
        assert_eq!(binding.cardinality, BindingCardinality::Many);
        let BindingSource::Query(query) = binding.source else {
            panic!("expected query source");
        };
        assert_eq!(query.items.len(), 4);
        assert_eq!(query.filters.len(), 2);
        assert_eq!(query.driver, QueryDriver::Item(1));
        assert!(matches!(query.items[0], QueryItemSpec::Entity(_)));
        assert!(matches!(
            &query.items[1],
            QueryItemSpec::Component {
                ty,
                access: BindingAccess::Read,
                cardinality: BindingCardinality::Required,
            } if tokens(ty) == "Transform"
        ));
        assert!(matches!(
            &query.items[2],
            QueryItemSpec::Component {
                ty,
                access: BindingAccess::Write,
                cardinality: BindingCardinality::Required,
            } if tokens(ty) == "BouncingBar"
        ));
        assert!(matches!(
            &query.items[3],
            QueryItemSpec::Component {
                ty,
                access: BindingAccess::Read,
                cardinality: BindingCardinality::Optional,
            } if tokens(ty) == "Velocity"
        ));
        assert_eq!(query.filters[0].kind, QueryFilterKind::With);
        assert_eq!(tokens(&query.filters[0].ty), "Active");
        assert_eq!(query.filters[1].kind, QueryFilterKind::Without);
        assert_eq!(tokens(&query.filters[1].ty), "Hidden");
    }

    #[test]
    fn with_filter_can_drive_entity_and_optional_items() {
        let binding = parse("rows: query!(Entity, optional Label; with Active;)");
        let BindingSource::Query(query) = binding.source else {
            panic!("expected query source");
        };
        assert_eq!(query.driver, QueryDriver::WithFilter(0));
        assert_eq!(query.items.len(), 2);
    }

    #[test]
    fn preserves_a_single_query_item() {
        let binding = parse("positions: query!(Position)");
        let BindingSource::Query(query) = binding.source else {
            panic!("expected query source");
        };
        assert_eq!(query.items.len(), 1);
        assert!(matches!(
            &query.items[0],
            QueryItemSpec::Component {
                ty,
                access: BindingAccess::Read,
                cardinality: BindingCardinality::Required,
            } if tokens(ty) == "Position"
        ));
    }

    #[test]
    fn rejects_query_without_positive_driver() {
        let message = error("rows: query!(optional Label)");
        assert!(message.contains("needs a required component item or `with` filter"));
    }

    #[test]
    fn rejects_duplicate_and_conflicting_filters() {
        let duplicate = error("rows: query!(Entity; with Active; with Active;)");
        assert!(duplicate.contains("duplicate `with` filter for `Active`"));

        let conflict = error("rows: query!(Entity; with Active; without Active;)");
        assert!(conflict.contains("cannot appear in both `with` and `without`"));
    }

    #[test]
    fn rejects_optional_mut_access() {
        let resource = error("value: res!(optional mut Value)");
        assert!(resource.contains("optional mutable resources are not supported"));
        let reverse_resource = error("value: res!(mut optional Value)");
        assert!(reverse_resource.contains("optional mutable resources are not supported"));

        let query = error("rows: query!(optional mut Value; with Active;)");
        assert!(query.contains("optional mutable query items are not supported"));
        let reverse_query = error("rows: query!(mut optional Value; with Active;)");
        assert!(reverse_query.contains("optional mutable query items are not supported"));

        let pattern = error("mut value: res!(mut Value)");
        assert!(pattern.contains("binding parameters must use a plain identifier"));
    }

    #[test]
    fn rejects_query_item_and_filter_arity_above_eight() {
        let items = error("rows: query!(A, B, C, D, E, F, G, H, I)");
        assert!(items.contains("supports at most 8 returned items"));

        let filters = error(
            "rows: query!(Entity; with A; with B; with C; with D; with E; with F; with G; with H; with I;)",
        );
        assert!(filters.contains("supports at most 8 filters"));
    }

    #[test]
    fn rejects_empty_or_duplicate_entity_query_items() {
        assert!(error("rows: query!()").contains("requires at least one returned item"));
        assert!(
            error("rows: query!(Entity, Entity; with Active;)").contains("may appear at most once")
        );
    }

    #[test]
    fn rejects_unknown_or_context_invalid_roles() {
        let unknown = error("value: mystery!(Value)");
        assert!(unknown.contains("unknown binding role `mystery!` in `#[system]`"));

        let context = error("value: component!(Value)");
        assert!(context.contains("binding role `component!` is not available in `#[system]`"));

        let qualified = error("value: crate::res!(Value)");
        assert!(qualified.contains("unknown binding role `crate :: res!` in `#[system]`"));

        let wrapped = error("value: Option<model!(Value)>");
        assert!(wrapped.contains("system parameters must use"));
    }

    #[test]
    fn preserves_nested_authored_types_without_normalizing_option() {
        let binding = parse("game: model!(Option<Option<GameModel>>)");
        assert_eq!(
            syntax_tokens(&binding.syntax),
            "model ! (Option < Option < GameModel >>)"
        );
        assert!(matches!(
            binding.logical_type,
            LogicalType::Explicit(ref ty) if tokens(ty) == "Option < Option < GameModel > >"
        ));
    }

    #[test]
    fn commands_rejects_arguments_and_roles_require_parentheses() {
        let arguments = error("commands: commands!(World)");
        assert!(arguments.contains("does not accept arguments"));

        let delimiters = error("time: res![Time]");
        assert!(delimiters.contains("binding roles use parentheses"));
    }

    #[test]
    fn system_parameter_set_enforces_runtime_tuple_boundaries() {
        let too_many = parameters(
            "a: res!(A), b: res!(B), c: res!(C), d: res!(D), e: res!(E), f: res!(F), g: res!(G), h: res!(H), i: res!(I)",
        );
        let error = match BindingSpec::parse_system_parameters(&too_many) {
            Ok(_) => panic!("expected system fetch arity to fail"),
            Err(error) => error,
        };
        assert!(
            error
                .to_string()
                .contains("at most 8 resource/query parameters")
        );

        let duplicate_commands = parameters("a: commands!(), b: commands!()");
        let error = match BindingSpec::parse_system_parameters(&duplicate_commands) {
            Ok(_) => panic!("expected duplicate commands binding to fail"),
            Err(error) => error,
        };
        assert!(error.to_string().contains("at most one `commands!()`"));

        let valid = parameters(
            "game: model!(Game), a: res!(A), b: res!(B), c: res!(C), d: res!(D), e: res!(E), f: res!(F), g: res!(G), h: query!(H), commands: commands!()",
        );
        assert_eq!(
            BindingSpec::parse_system_parameters(&valid).unwrap().len(),
            10
        );
    }

    #[test]
    fn diagnostics_point_at_the_offending_parser_token() {
        let cases = [
            ("value: mystery!(Value)", "mystery"),
            ("value: res!(optional mut Value)", "mut"),
            ("rows: query!(Entity; with Active; with Active;)", "Active"),
            ("rows: query!(A, B, C, D, E, F, G, H, I)", "I"),
        ];
        for (source, expected) in cases {
            let error = diagnostic(source);
            if let Some(actual) = error.span().source_text() {
                assert_eq!(actual, expected, "wrong diagnostic span for `{source}`");
            } else {
                // proc-macro2 omits source locations unless its optional
                // span-locations feature is enabled. The emitted diagnostic
                // must still retain the parser-selected span.
                assert!(
                    error
                        .to_compile_error()
                        .into_iter()
                        .all(|token| token.span().source_text().is_none())
                );
            }
        }
    }
}
