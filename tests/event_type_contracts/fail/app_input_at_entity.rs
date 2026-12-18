use mirui::input::event::contract::*;
use mirui::prelude::Rotary;

#[mirui::component]
struct Node;

fn entity<E: Event>(_: EventKey<E>)
where
    E::Route: EntityRoute,
    E::Source: EntitySourceFor<Node>,
{
}

fn main() {
    entity(Rotary::EVENT);
}
