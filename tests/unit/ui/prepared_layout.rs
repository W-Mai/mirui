use super::*;
use crate::app::App;
use crate::ui::View;
use std::cell::Cell;
use std::rc::Rc;

struct Work {
    active: bool,
    needed: bool,
    prepares: Rc<Cell<usize>>,
    drops: Rc<Cell<usize>>,
}

#[derive(Default)]
struct Participant(Option<Rc<Cell<usize>>>);

impl Drop for Participant {
    fn drop(&mut self) {
        if let Some(drops) = &self.0 {
            drops.set(drops.get() + 1);
        }
    }
}

impl LayoutParticipant for Participant {
    fn active(world: &World) -> bool {
        world.resource::<Work>().is_some_and(|work| work.active)
    }
    fn needed(world: &World) -> bool {
        world
            .resource::<Work>()
            .is_some_and(|work| work.active && work.needed)
    }
    fn prepare(&mut self, world: &World, _: &[Entity]) -> bool {
        let work = world.resource::<Work>().unwrap();
        work.prepares.set(work.prepares.get() + 1);
        self.0.get_or_insert_with(|| Rc::clone(&work.drops));
        false
    }
    fn has_geometry(&self) -> bool {
        false
    }
    fn needs_geometry(&self, _: Entity) -> bool {
        false
    }
    fn invalidate(&mut self) {}
    fn reconcile(
        &mut self,
        _: &mut World,
        _: &mut PreparedLayout<'_>,
    ) -> Result<PropertyChange, crate::ui::render_system::TextLayoutFailure> {
        Ok(PropertyChange::Unchanged)
    }
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

#[test]
fn idle_maintenance_does_not_create_or_prepare_participants_and_retires_exits() {
    let mut app = App::headless(16, 16);
    app.with_widget(
        View::systems_only("IdleParticipant", &[]).with_prepared_layout::<Participant>(),
    );
    let prepares = Rc::new(Cell::new(0));
    let drops = Rc::new(Cell::new(0));
    app.add_resource(Work {
        active: true,
        needed: false,
        prepares: Rc::clone(&prepares),
        drops: Rc::clone(&drops),
    });
    let mut participants = LayoutParticipants::default();
    participants.retire_inactive(&app.world);
    assert!(participants.entries.is_empty());
    assert_eq!(prepares.get(), 0);

    app.world.resource_mut::<Work>().unwrap().needed = true;
    participants.prepare(&app.world, &[]);
    assert_eq!(prepares.get(), 1);
    let revision = participants.revision();
    app.world.resource_mut::<Work>().unwrap().needed = false;
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..8 {
                participants.retire_inactive(&app.world);
            }
        }),
        0
    );
    assert_eq!(prepares.get(), 1);
    assert_eq!(drops.get(), 0);
    assert_eq!(participants.revision(), revision);

    app.world.resource_mut::<Work>().unwrap().needed = true;
    participants.prepare(&app.world, &[]);
    assert_eq!(prepares.get(), 2);
    assert_eq!(drops.get(), 0);
    app.world.resource_mut::<Work>().unwrap().active = false;
    participants.retire_inactive(&app.world);
    assert_eq!(drops.get(), 1);
    assert!(participants.entries.is_empty());
    assert_eq!(participants.entries.capacity(), 0);
    assert!(participants.revision() > revision);

    app.world.resource_mut::<Work>().unwrap().active = true;
    participants.prepare(&app.world, &[]);
    app.world.remove_resource::<crate::ui::view::ViewRegistry>();
    participants.retire_inactive(&app.world);
    assert_eq!(drops.get(), 2);
    assert!(participants.entries.is_empty());
}
