//! Native API bindings for dynamic modules.
//!
//! The `#[mirui::native]` annotation turns a type, an `impl` block, a free
//! function, a resource, an event, a widget, a component, an exported model
//! or an exported compose into two things:
//!
//! - a `'static` description ([`mirui_schema::api`]) that the dynamic-module
//!   compiler type-checks against;
//! - thunks that unpack VM slots, call the native implementation, and pack
//!   the result.
//!
//! Thunks are generic over [`NativeAbi`]; the VM supplies the concrete slot,
//! context and trap types. [`native_manifest!`](crate::native_manifest)
//! collects the annotated items of one crate into one [`ApiDescription`] and
//! one thunk table in callable order.
//!
//! Slot layout: `bool`, `char`, integers up to 32 bits, `f32`, `Fixed`,
//! `Color`, strings, `Entity` and opaque handles take one slot; `i64`, `u64`
//! and `f64` take two (low word first); structs and tuples concatenate their
//! fields; enums are one tag slot (declaration index) followed by the widest
//! payload. A `&mut self` method writes the updated receiver to the first
//! result slots, followed by its return value.

mod abi;
mod impls;
mod manifest;
mod route;

#[doc(hidden)]
pub use abi::check_slots as __check_slots;
pub use abi::{ApiType, ApiValue, NativeAbi, NativeFragment, NativeTrap, Thunk};
pub use manifest::Mirui;
pub use mirui_schema::api::*;
pub use route::{ApiEventOptions, ApiRoute};

/// One crate's native API: its description and its thunk table in callable
/// order. Implemented by [`native_manifest!`](crate::native_manifest).
pub trait NativeApi {
    fn description() -> &'static ApiDescription;
    fn thunks<A: NativeAbi>() -> alloc::vec::Vec<Thunk<A>>;
}

/// The description file (`mircc --extension <file>`) of a crate's API.
pub fn encode_description<N: NativeApi>() -> alloc::vec::Vec<u8> {
    wire::encode(N::description())
}

/// Write the description file of a crate's API, e.g. from an example or a
/// build helper of the extension crate.
#[cfg(feature = "std")]
pub fn write_description_file<N: NativeApi>(
    path: impl AsRef<std::path::Path>,
) -> std::io::Result<()> {
    std::fs::write(path, encode_description::<N>())
}

#[doc(hidden)]
pub mod __private {
    pub use crate::__macro_support::DeferredCommands;
    pub use crate::ecs::{Entity, World};
    pub use crate::input::event::contract::Event;
    pub use ::core::any::Any;
    pub use ::core::result::Result::{self, Err, Ok};
    pub use mirui_schema::widget::DefaultDirection;

    use super::{Caps, FnDesc, ParamDesc, Receiver, TyRef};

    /// Constructor parameters and builder methods of a component, from a
    /// `#[native(builders)]` impl block.
    #[derive(Clone, Copy)]
    pub struct BuildersDesc {
        pub ctor: &'static [ParamDesc],
        pub builders: &'static [FnDesc],
    }
    use crate::ui::layout::FlexDirection;
    use crate::ui::{Children, Parent, Style, Widget};

    /// Filler for `const` array assembly in `native_manifest!`.
    pub const PLACEHOLDER_FN: FnDesc = FnDesc {
        name: "",
        receiver: Receiver::None,
        params: &[],
        ret: TyRef::Unit,
        caps: Caps::PURE,
        is_const: false,
    };

    /// Spawn a widget entity carrying `W::default()` under `parent`.
    pub fn spawn_widget<W: Default + 'static>(
        world: &mut World,
        parent: Entity,
        direction: DefaultDirection,
        greedy_viewport: bool,
    ) -> Entity {
        let entity = world.spawn_empty();
        world.insert(entity, Widget);
        world.insert(entity, Children(alloc::vec::Vec::new()));
        let mut style = Style::default();
        style.layout.direction = match direction {
            DefaultDirection::Row => FlexDirection::Row,
            DefaultDirection::Column => FlexDirection::Column,
            DefaultDirection::Stack => FlexDirection::Stack,
        };
        if greedy_viewport {
            style.layout.grow = crate::types::Fixed::ONE;
            style.layout.min_width = crate::types::Dimension::ZERO;
            style.layout.min_height = crate::types::Dimension::ZERO;
        }
        world.insert(entity, style);
        world.insert(entity, W::default());
        world.insert(entity, Parent(parent));
        if let Some(children) = world.get_mut::<Children>(parent) {
            children.0.push(entity);
        } else {
            world.insert(parent, Children(alloc::vec![entity]));
        }
        crate::ui::attach_handlers_for(world, entity);
        entity
    }

    /// Run `f` with a fresh command queue, then apply the staged commands.
    pub fn run_with_commands<R>(
        world: &mut World,
        f: impl FnOnce(&mut World, DeferredCommands<'_>) -> R,
    ) -> Result<R, crate::ecs::CommandError> {
        let mut queue = crate::ecs::commands::CommandQueue::default();
        let mut batch = queue.begin();
        let result = f(world, batch.commands());
        batch.finish(world)?;
        Ok(result)
    }

    /// Largest of `values`, for enum payload widths in `const` context.
    pub const fn max_slots(values: &[usize]) -> usize {
        let mut max = 0;
        let mut i = 0;
        while i < values.len() {
            if values[i] > max {
                max = values[i];
            }
            i += 1;
        }
        max
    }

    pub const fn sum_slots(values: &[usize]) -> usize {
        let mut sum = 0;
        let mut i = 0;
        while i < values.len() {
            sum += values[i];
            i += 1;
        }
        sum
    }
}
