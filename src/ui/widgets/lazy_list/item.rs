use crate::core::model::{BindType, ModelItemId, RegisteredModel};

/// The current index and optional Model identity of one retained list cell.
///
/// LazyList owns the instance. Read `index()` and `id()` inside property bindings and event callbacks so reused cells follow their current item. Generated rows have no Model ID.
#[crate::model(export)]
pub struct ListItem {
    #[export(skip)]
    index: u32,
    #[export(skip)]
    id: Option<ModelItemId>,
    #[export(skip)]
    active: bool,
    #[export(skip)]
    selected: bool,
}

#[crate::model]
impl ListItem {
    #[observe]
    pub fn index(&self) -> u32 {
        self.index
    }

    #[observe]
    pub fn id(&self) -> Option<ModelItemId> {
        self.id
    }

    /// Whether this cell is the active keyboard/cursor item in an attached [`super::super::ListSelection`].
    #[observe]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Whether this cell is selected in an attached [`super::super::ListSelection`].
    #[observe]
    pub fn is_selected(&self) -> bool {
        self.selected
    }

    #[native(skip)]
    pub(crate) fn rebind(&mut self, index: u32, id: Option<ModelItemId>) {
        self.index = index;
        self.id = id;
    }

    #[native(skip)]
    pub(crate) fn set_selection(&mut self, active: bool, selected: bool) {
        self.active = active;
        self.selected = selected;
    }
}

pub type ItemHandle = <ListItem as BindType>::Shared;

pub(crate) struct CellItem {
    pub list: crate::ecs::Entity,
    pub handle: ItemHandle,
    _registration: RegisteredModel<ListItem>,
}

impl crate::ecs::Component for CellItem {}

impl CellItem {
    pub fn new(
        world: &mut crate::ecs::World,
        list: crate::ecs::Entity,
        index: u32,
        id: Option<ModelItemId>,
        active: bool,
        selected: bool,
    ) -> Self {
        let (registration, handle) = crate::core::model::register(
            world,
            ListItem {
                index,
                id,
                active,
                selected,
            },
        );
        Self {
            list,
            handle,
            _registration: registration,
        }
    }
}
