#![deny(warnings)]

use mirui::input::event::contract::*;
use mirui::prelude::{
    DragCancel, DragEnd, DragMove, DragStart, HostInteraction, Key, LongPress, Magnify,
    MemoryWarning, Pinch, PointerCancel, PointerDown, PointerMove, PointerUp, Quit, Resumed,
    Rotary, Rotate, Started, Suspended, Tap, TextCommitted, Wheel,
};
use mirui::ui::widgets::{Checkbox, ProgressBar, Slider, Switch, TabBar, TextEditing};

fn widget<W: mirui::ecs::Component, E>(_: EventKey<E>)
where
    E: Event<Route = EntityNotification, Source = WidgetSource<W>, Options = ()>,
{
}

#[mirui::component]
struct Node;

fn entity<E: Event>(_: EventKey<E>)
where
    E::Route: EntityRoute,
    E::Source: EntitySourceFor<Node>,
{
}

fn app<E: Event>(_: EventKey<E>)
where
    E::Route: AppRoute,
    E::Source: AppEventSource,
{
}

fn notice<E: Event>(_: EventKey<E>)
where
    (): EventResult<E::Route>,
{
}

fn main() {
    widget::<Slider, _>(Slider::ValueChanged);
    widget::<Slider, _>(Slider::DragStarted);
    widget::<Slider, _>(Slider::DragEnded);
    widget::<Switch, _>(Switch::Toggled);
    widget::<Checkbox, _>(Checkbox::Toggled);
    widget::<ProgressBar, _>(ProgressBar::ValueChanged);
    widget::<TabBar, _>(TabBar::SelectionChanged);
    widget::<TextEditing, _>(TextEditing::Changed);
    notice(Slider::ValueChanged);
    notice(Slider::DragStarted);
    notice(Slider::DragEnded);
    notice(Switch::Toggled);
    notice(Checkbox::Toggled);
    notice(ProgressBar::ValueChanged);
    notice(TabBar::SelectionChanged);
    notice(TextEditing::Changed);
    entity(Tap::EVENT);
    entity(LongPress::EVENT);
    entity(DragStart::EVENT);
    entity(DragMove::EVENT);
    entity(DragEnd::EVENT);
    entity(DragCancel::EVENT);
    entity(Pinch::EVENT);
    entity(Rotate::EVENT);
    entity(Key::EVENT);
    entity(TextCommitted::EVENT);
    entity(PointerDown::EVENT);
    entity(PointerMove::EVENT);
    entity(PointerUp::EVENT);
    entity(PointerCancel::EVENT);
    entity(Wheel::EVENT);
    entity(Magnify::EVENT);
    app(Key::EVENT);
    app(TextCommitted::EVENT);
    app(PointerDown::EVENT);
    app(PointerMove::EVENT);
    app(PointerUp::EVENT);
    app(PointerCancel::EVENT);
    app(Wheel::EVENT);
    app(Magnify::EVENT);
    app(Rotary::EVENT);
    app(Started::EVENT);
    app(Suspended::EVENT);
    app(Resumed::EVENT);
    app(MemoryWarning::EVENT);
    app(HostInteraction::EVENT);
    app(Quit::EVENT);
    notice(Started::EVENT);
    notice(Suspended::EVENT);
    notice(Resumed::EVENT);
    notice(MemoryWarning::EVENT);
    notice(HostInteraction::EVENT);
    notice(Quit::EVENT);
}
