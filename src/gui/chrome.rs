//! The window's own frame: the bar it is held by, the three buttons at its end
//! and, where the system leaves that to us, the edges it is sized with.
//!
//! On Windows the system still does the work: the bar and the buttons say what
//! they are when it asks (`WindowControlArea`), so snapping, the snap layouts
//! over the maximise button and the window menu are the ones people know. On
//! Linux the bar asks the compositor itself. Where a desktop insists on drawing
//! its own bar (X11 without a compositor) ours leaves the buttons out.

use super::Measured;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    div, prelude::*, AnyView, App, Context, CursorStyle, Decorations, Div, MouseButton, ResizeEdge, SharedString,
    Stateful, Window, WindowControlArea,
};

use super::skin::{self, px, raw, Mark, Skin, BAR, PAD};

/// One of the three at the end of the bar.
const BUTTON: f32 = 44.0;

/// The Settings card ends at the near edge of the window controls.
/// Each button occupies its own rounded width.
pub fn controls_width(sk: &Skin, window: &Window) -> gpui::Pixels {
    let can = window.window_controls();
    sk.snap(px(BUTTON)) * (1 + u8::from(can.minimize) + u8::from(can.maximize)) as f32
}

pub type Close = Rc<dyn Fn(&mut Window, &mut App)>;

/// Whether the frame is ours to draw.
pub fn ours(window: &Window) -> bool {
    cfg!(windows) || matches!(window.window_decorations(), Decorations::Client { .. })
}

/// The button went down on the bar and has not moved yet. A window move starts
/// with the first movement, or a double click would never arrive.
static HELD: AtomicBool = AtomicBool::new(false);

/// A bar the window can be dragged by. What is pressed on it has to
/// [`occlude`](InteractiveElement::occlude), or it drags as well.
pub fn grip(bar: Div) -> Stateful<Div> {
    let bar = bar.measured("grip").window_control_area(WindowControlArea::Drag);
    if cfg!(windows) {
        return bar;
    }
    bar.on_mouse_down(MouseButton::Left, |e, window, _| {
        HELD.store(e.click_count < 2, Ordering::Relaxed);
        if e.click_count == 2 {
            window.zoom_window();
        }
    })
    .on_mouse_up(MouseButton::Left, |_, _, _| HELD.store(false, Ordering::Relaxed))
    .on_mouse_move(|e, window, _| {
        if HELD.swap(false, Ordering::Relaxed) && e.pressed_button == Some(MouseButton::Left) {
            window.start_window_move();
        }
    })
    .on_mouse_down(MouseButton::Right, |e, window, _| window.show_window_menu(e.position))
}

/// Minimise, maximise and close, as tall as the bar and flush with its corner:
/// thrown at the corner of a maximised window, the pointer lands on them.
pub fn controls(sk: &Skin, window: &Window, close: Close) -> Option<Div> {
    if !ours(window) {
        return None;
    }
    let can = window.window_controls();
    let mut row = div().flex().flex_none().h_full();
    let full = if window.is_maximized() { Mark::Restore } else { Mark::Maximise };
    for (id, area, sign, show) in [
        ("minimise", WindowControlArea::Min, Mark::Minimise, can.minimize),
        ("maximise", WindowControlArea::Max, full, can.maximize),
        ("close", WindowControlArea::Close, Mark::Close, true),
    ] {
        if !show {
            continue;
        }
        let (face, ink) = if id == "close" { (sk.danger, sk.shade) } else { (sk.panel2, sk.ink) };
        let soft = sk.ink_soft;
        let close = close.clone();
        row = row.child(
            div()
                .measured(id)
                .occlude()
                .window_control_area(area)
                .w(px(BUTTON))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(soft)
                .hover(move |s| s.bg(face).text_color(ink))
                .child(skin::plain_mark(sign))
                .when(!cfg!(windows), |d| {
                    d.on_click(move |_, window, cx| match area {
                        WindowControlArea::Min => window.minimize_window(),
                        WindowControlArea::Max => window.zoom_window(),
                        _ => close(window, cx),
                    })
                }),
        );
    }
    Some(row)
}

/// The edges a window without a system frame is sized with.
pub fn edges(window: &Window) -> Vec<Div> {
    let Decorations::Client { tiling } = window.window_decorations() else { return Vec::new() };
    if window.is_maximized() || window.is_fullscreen() {
        return Vec::new();
    }
    let (w, c) = (raw(5.0), raw(14.0));
    let strip = |edge: ResizeEdge, cursor: CursorStyle| {
        div().absolute().occlude().cursor(cursor).on_mouse_down(MouseButton::Left, move |_, window, _| {
            window.start_window_resize(edge)
        })
    };
    let mut all = Vec::new();
    if !tiling.top {
        all.push(strip(ResizeEdge::Top, CursorStyle::ResizeUpDown).top_0().left_0().right_0().h(w));
    }
    if !tiling.bottom {
        all.push(strip(ResizeEdge::Bottom, CursorStyle::ResizeUpDown).bottom_0().left_0().right_0().h(w));
    }
    if !tiling.left {
        all.push(strip(ResizeEdge::Left, CursorStyle::ResizeLeftRight).left_0().top_0().bottom_0().w(w));
    }
    if !tiling.right {
        all.push(strip(ResizeEdge::Right, CursorStyle::ResizeLeftRight).right_0().top_0().bottom_0().w(w));
    }
    // the corners last, so they lie over the edges that meet there
    if !tiling.top && !tiling.left {
        all.push(strip(ResizeEdge::TopLeft, CursorStyle::ResizeUpLeftDownRight).top_0().left_0().w(c).h(w));
    }
    if !tiling.top && !tiling.right {
        all.push(strip(ResizeEdge::TopRight, CursorStyle::ResizeUpRightDownLeft).top_0().right_0().w(c).h(w));
    }
    if !tiling.bottom && !tiling.left {
        all.push(strip(ResizeEdge::BottomLeft, CursorStyle::ResizeUpRightDownLeft).bottom_0().left_0().w(c).h(c));
    }
    if !tiling.bottom && !tiling.right {
        all.push(strip(ResizeEdge::BottomRight, CursorStyle::ResizeUpLeftDownRight).bottom_0().right_0().w(c).h(c));
    }
    all
}

/// The frame around a screen that has a window to itself.
pub struct Shell {
    pub view: AnyView,
    pub title: SharedString,
    pub zoom: f32,
    pub close: Close,
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        skin::set_zoom(self.zoom, window);
        let sk = Skin::now(window, cx);
        let bar = grip(sk.plate().flex().flex_none().items_center().h(px(BAR)))
            .child(div().flex_1().min_w_0().overflow_hidden().px(px(PAD)).child(sk.title(self.title.clone())))
            .child(super::cover_sign(&sk))
            .children(controls(&sk, window, self.close.clone()));
        div().relative().size_full().flex().flex_col().bg(sk.bg)
            .on_key_down(|e, window, cx| match skin::stroke(e).as_str() {
                "tab" => window.focus_next(cx),
                "shift-tab" => window.focus_prev(cx),
                _ => {}
            })
            .child(bar)
            .child(div().flex_1().min_h_0().child(self.view.clone()))
            .children(edges(window))
    }
}
