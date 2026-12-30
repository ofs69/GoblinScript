//! Model choice belongs to the current batch or script. Only the star changes
//! which model the window will start with next time.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{div, point, prelude::*, Anchor, App, Bounds, Context, Div, Global, Pixels, SharedString};

use super::skin::{fade, mark, px, raw, Icon, Mark, Skin, CTL, GAP, PAD, ROW};
use super::{tip, Measured, Screen};
use crate::{settings::Settings, t};

struct Favorite(Option<String>);
impl Global for Favorite {}

pub(super) struct Picker {
    bounds: Rc<Cell<Bounds<Pixels>>>,
    open: bool,
    // Keep targets still while starring. Sort the favorite first on the next open.
    first: Option<String>,
}

impl Picker {
    pub fn new(settings: &Settings, cx: &mut App) -> Self {
        cx.set_global(Favorite(settings.favorite_model.clone()));
        Self { bounds: Rc::default(), open: false, first: None }
    }

    pub fn close(&mut self) -> bool {
        std::mem::take(&mut self.open)
    }

    pub fn field<V: Screen>(
        &self, sk: &Skin, names: &[String], current: &str, cx: &Context<V>,
        picker: fn(&mut V) -> &mut Picker, select: fn(&mut V, String),
    ) -> Div {
        let favorite = cx.global::<Favorite>().0.as_deref();
        let first = if self.open { self.first.as_deref() } else { favorite };
        let mut order: Vec<_> = names.iter().enumerate().collect();
        order.sort_by_key(|(_, n)| first != Some(n.as_str()));
        let at = order.iter().position(|(_, n)| n.as_str() == current);
        let previous = at.and_then(|i| i.checked_sub(1)).map(|i| order[i].1.clone());
        let next = order.get(at.map_or(0, |i| i + 1)).map(|(_, n)| (*n).clone());
        let label = |name: &str| sk.text(name.to_owned()).min_w_0().flex_1().overflow_hidden().text_ellipsis();
        let star = |on| sk.plain(if on { "\u{2605}" } else { "\u{2606}" })
            .text_size(px(18.0)).text_color(if on { sk.warn } else { sk.ink_soft });
        let button = sk.dropdown("model", self.open).w_full().h_full().px(px(GAP))
            .role(gpui::Role::Button).aria_label(format!("{}: {current}", t!("bench.script")))
            .children((favorite == Some(current)).then(|| star(true)))
            .child(label(current))
            .child(mark(if self.open { Mark::Up } else { Mark::Down }, sk.ink))
            .on_key_down(cx.listener(move |v, e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.modifiers.modified() {
                    return;
                }
                let target = match e.keystroke.key.as_str() {
                    "left" => &previous,
                    "right" => &next,
                    _ => return,
                };
                if let Some(name) = target {
                    picker(v).close();
                    select(v, name.clone());
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .on_click(cx.listener(move |v, _, _, cx| {
                let menu = picker(v);
                if !menu.close() {
                    menu.first = cx.global::<Favorite>().0.clone();
                    menu.open = true;
                }
                cx.notify();
            }));
        let bounds = self.bounds.clone();
        // measured around the key, whose own bounds move when it is pressed
        let field = div().relative().flex_1().min_w_0().h(px(CTL)).child(div().size_full().child(button))
            .on_children_prepainted(move |children, _, _| bounds.set(children[0]));
        if !self.open {
            return field;
        }
        // where the key stands while it is down
        let mut at = self.bounds.get();
        at.origin.y += px(1.0);
        let frame = sk.popup_frame().w(at.size.width)
            .on_mouse_down_out(cx.listener(move |v, e: &gpui::MouseDownEvent, _, cx| {
                if !at.contains(&e.position) {
                    picker(v).close();
                    cx.notify();
                }
            }));
        // Only the rows scroll. Keep the border and padding fixed around
        // the viewport so both ends show eight whole rows with equal insets.
        let slot = sk.slot().w_full().p(px(2.0) - raw(1.0));
        let mut list = div().measured("model-list").w_full().flex().flex_col()
            .max_h(sk.snap(px(ROW)) * 8.0).overflow_y_scroll();
        // lets the light on the chosen row through
        let hot = fade(sk.edge, 0.25);
        for (i, name) in order {
            let on = favorite == Some(name);
            let chosen = name == current;
            let target = name.clone();
            let toggle = sk.row_key(SharedString::from(format!("favorite-{i}")))
                .w(px(ROW)).flex_none().justify_center()
                .hover(|s| s.bg(hot)).child(star(on))
                .tooltip(tip(if on { t!("model.unstar") } else { t!("model.star") }))
                .on_click(cx.listener(move |_, _, _, cx| {
                    let mut settings = Settings::load();
                    settings.favorite_model = (!on).then(|| target.clone());
                    settings.save();
                    cx.set_global(Favorite(settings.favorite_model));
                    cx.notify();
                }));
            let target = name.clone();
            let pick = sk.row_key(SharedString::from(format!("model-{i}")))
                .flex_1().min_w_0().gap(px(GAP)).pl(px(GAP)).pr(px(PAD))
                .child(label(name)).children(chosen.then(|| sk.icon(Icon::Check).text_color(sk.hi_bright)))
                .tooltip(tip(name.clone()))
                .on_click(cx.listener(move |v, _, window, cx| {
                    picker(v).close();
                    if !chosen {
                        select(v, target.clone());
                    }
                    window.focus(v.focus(), cx);
                    cx.notify();
                }));
            let row = div().id(("model-row", i)).flex().flex_none().items_center().h(px(ROW)).w_full()
                .when(!chosen, |s| s.hover(|s| s.bg(sk.panel)))
                .when(chosen, |s| sk.chosen(s));
            list = list.child(row.child(toggle).child(pick));
        }
        field.child(gpui::deferred(
            gpui::anchored().attach(at, Anchor::BottomLeft).offset(point(px(0.), px(4.)))
                .snap_to_window_with_margin(px(GAP)).child(frame.child(slot.child(list))),
        ))
    }
}
