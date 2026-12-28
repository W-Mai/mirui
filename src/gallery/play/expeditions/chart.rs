//! Decorations under the six equally spaced chapter and station controls.
use super::ExpeditionUiModel;
use crate::gallery::play::{art::Tiles, paint::PlayPainter};
use crate::prelude::*;

#[component]
pub(crate) struct ChartTabs {
    pub(crate) expedition: model!(ExpeditionUiModel),
    pub(crate) selected: u8,
    pub(crate) other: u8,
}

#[view(component=ChartTabs,name="ChartTabs",priority=61)]
pub(crate) fn chart_tabs_render(
    component: component!(),
    expedition: model!(component.expedition, watch(chapter)),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    let r = paint.rect();
    let gap = Fixed::from_int(6);
    let pitch = (r.w + gap) / 6;
    for i in 0..6 {
        let selected = i == i32::from(expedition.chapter());
        let slot = if selected {
            component.selected
        } else {
            component.other
        };
        let y = if selected {
            Fixed::ZERO
        } else {
            Fixed::from_int(2)
        };
        tiles.cap(
            paint,
            slot,
            Rect::new(r.x + pitch * i, r.y + y, pitch - gap, r.h - y),
            if selected { 255 } else { 195 },
        );
    }
}

#[component]
pub(crate) struct RouteLine(pub(crate) Color);

#[view(component=RouteLine,name="RouteLine",priority=61)]
pub(crate) fn route_render(component: component!(), paint: paint!()) {
    let r = paint.rect();
    let mid = r.y + r.h / 2 - Fixed::from_int(11);
    let gap = Fixed::from_int(7);
    let pitch = (r.w + gap) / 6;
    let first = r.x + (pitch - gap) / 2;
    let mut p = PlayPainter::new(paint, paint.transform());
    let ink = component.0;
    for i in 0..5 {
        let x = first + pitch * i;
        p.fill(
            Rect::new(x + Fixed::from_int(10), mid, pitch - Fixed::from_int(20), 1),
            Color { a: 118, ..ink },
            Fixed::ZERO,
        );
        p.circle(
            Point::new(x + pitch / 2, mid + Fixed::HALF),
            Fixed::from_ratio(3, 2),
            ink,
        );
    }
}
