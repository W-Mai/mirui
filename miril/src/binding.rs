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
#[path = "../tests/unit/binding.rs"]
mod tests;
