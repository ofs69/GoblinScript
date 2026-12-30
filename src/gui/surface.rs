//! A patch of window that is painted by hand and answers the mouse by hand:
//! the strip, the gauge, a knob's bar, the crop rect, the VR view.

use gpui::{
    canvas, fill, point, size, App, Background, Rgba, Bounds, Context, Entity, HitboxBehavior, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollEvent, SharedString,
    TextAlign, TextRun, Window,
};

use super::skin::{fade, px, raw, sheen, Skin, GAP};

/// What the mouse did, in fractions-free window pixels.
#[derive(Clone, Copy, Debug)]
pub enum Touch {
    Down { at: Point<Pixels>, clicks: usize },
    /// The right button.
    Menu { at: Point<Pixels> },
    /// The left button is held; `at` may be outside the surface.
    Drag { at: Point<Pixels>, shift: bool },
    Up,
    /// The middle button, which scrubs and takes hold of nothing.
    Middle { at: Point<Pixels>, held: Held },
    /// Wheel notches, up positive.
    Wheel { by: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Held {
    Down,
    Drag,
    Up,
}

/// `ink` paints it, `on` hears the mouse, and the wheel only where `wheel` says
/// so: a knob in a scrolling rack must not turn because the rack was scrolled. Drags and releases are delivered to
/// every surface of the view, wherever the pointer went: which of them was
/// grabbed is the view's to remember.
pub fn surface<V: 'static>(
    _name: &'static str,
    view: &Entity<V>,
    wheel: bool,
    ink: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static,
    on: impl Fn(&mut V, Touch, Bounds<Pixels>, &mut Window, &mut Context<V>) + 'static,
) -> gpui::Canvas<gpui::Hitbox> {
    let view = view.clone();
    canvas(
        |b, window: &mut Window, _| window.insert_hitbox(b, HitboxBehavior::Normal),
        move |b, hit: gpui::Hitbox, window: &mut Window, cx| {
            #[cfg(feature = "ui-lab")]
            super::lab::mark(_name, b, window);
            ink(b, window, cx);
            let on = std::rc::Rc::new(on);
            let tell = {
                let (view, on) = (view.clone(), on.clone());
                move |t: Touch, window: &mut Window, cx: &mut App| {
                    view.update(cx, |v, cx| on(v, t, b, window, cx));
                }
            };
            let (say, over) = (tell.clone(), hit.clone());
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if !phase.bubble() || !over.is_hovered(window) {
                    return;
                }
                match e.button {
                    MouseButton::Left => say(
                        Touch::Down { at: e.position, clicks: e.click_count },
                        window,
                        cx,
                    ),
                    MouseButton::Right => say(Touch::Menu { at: e.position }, window, cx),
                    MouseButton::Middle => say(Touch::Middle { at: e.position, held: Held::Down }, window, cx),
                    _ => {}
                }
            });
            let say = tell.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                match e.pressed_button {
                    Some(MouseButton::Left) => say(Touch::Drag { at: e.position, shift: e.modifiers.shift }, window, cx),
                    Some(MouseButton::Middle) => say(Touch::Middle { at: e.position, held: Held::Drag }, window, cx),
                    _ => {}
                }
            });
            let say = tell.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                match e.button {
                    MouseButton::Left => say(Touch::Up, window, cx),
                    MouseButton::Middle => say(Touch::Middle { at: e.position, held: Held::Up }, window, cx),
                    _ => {}
                }
            });
            if !wheel {
                return;
            }
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                if phase.bubble() && hit.is_hovered(window) {
                    let d = e.delta.pixel_delta(raw(20.0));
                    let by = f32::from(d.y) / 60.0;
                    if by != 0.0 {
                        tell(Touch::Wheel { by }, window, cx);
                        cx.stop_propagation();
                    }
                }
            });
        },
    )
}

/// One painted line of text with its middle at `at.y`; its width comes back.
pub fn print(
    sk: &Skin,
    s: impl Into<SharedString>,
    at: Point<Pixels>,
    color: gpui::Rgba,
    align: TextAlign,
    window: &mut Window,
    cx: &mut App,
) -> Pixels {
    print_in(sk.face(), s, at, color, align, window, cx)
}

/// The same in a face of one's own.
pub fn print_in(
    (font, size): (gpui::Font, Pixels),
    s: impl Into<SharedString>,
    at: Point<Pixels>,
    color: gpui::Rgba,
    align: TextAlign,
    window: &mut Window,
    cx: &mut App,
) -> Pixels {
    let s: SharedString = s.into();
    let run = TextRun {
        len: s.len(),
        font,
        color: color.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(s, size, &[run], None);
    let w = line.width();
    let x = match align {
        TextAlign::Left => at.x,
        TextAlign::Center => at.x - w / 2.0,
        TextAlign::Right => at.x - w,
    };
    let _ = line.paint(point(x, at.y - size * 0.6), size * 1.2, TextAlign::Left, None, window, cx);
    w
}

/// Round a moving shape's origin and size separately. Rounding both
/// corners can change its size by a pixel as it moves.
pub fn centered(sk: &Skin, center: Point<Pixels>, width: f32, height: f32) -> Bounds<Pixels> {
    let (w, h) = (sk.snap(px(width)), sk.snap(px(height)));
    let origin = point(sk.snap(center.x - w / 2.0), sk.snap(center.y - h / 2.0));
    Bounds::new(origin, size(w, h))
}

/// Keep markers a constant width, including at the first and last frame.
pub fn marker(window: &mut Window, sk: &Skin, b: Bounds<Pixels>, x: Pixels, width: Pixels, ink: Rgba) {
    let width = sk.snap(width).min(b.size.width);
    let left = sk.snap(x - width / 2.0).min(b.right() - width).max(b.left());
    window.paint_quad(fill(Bounds::new(point(left, b.top()), size(width, b.size.height)), ink));
}

/// How wide a slider's cap and its readout are.
const CAP: f32 = 10.0;
const READ: f32 = 72.0;

/// The part of a slider that is slid along.
pub fn groove(b: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::new(b.origin, size(b.size.width - px(READ + GAP), b.size.height))
}

/// How far along a slider `at` is, 0 to 1: the middle of the cap goes where the
/// pointer is.
pub fn slid(b: Bounds<Pixels>, at: Point<Pixels>) -> f64 {
    let g = groove(b);
    let run = f32::from(g.size.width - px(CAP)).max(1.0);
    (f32::from(at.x - g.origin.x - px(CAP / 2.0)) / run).clamp(0.0, 1.0) as f64
}

/// A cap that is pushed: its face, a dark side below it and a lit notch.
pub fn cap(window: &mut Window, b: Bounds<Pixels>, sk: &Skin, notch: Rgba, upright: bool) {
    // A moving cap keeps the same width, border and centred notch everywhere.
    // Rounding its two ends separately changes its shape as it slides.
    let b = b.map(|d| sk.snap(d));
    let mut q = |x: Pixels, y: Pixels, w: Pixels, h: Pixels, c: Background| {
        window.paint_quad(fill(Bounds::new(point(b.origin.x + x, b.origin.y + y), size(w, h)), c));
    };
    let (none, one) = (raw(0.0), sk.border());
    let (w, h) = (b.size.width, b.size.height);
    let black = |a: f32| Rgba { r: 0.0, g: 0.0, b: 0.0, a };
    q(none - one, none - one, w + one * 2.0, h + one * 2.0 + sk.snap(px(2.0)), black(0.75).into());
    q(none, none, w, h, sheen(sk.edge, 0.25, 0.3));
    q(none, none, w, one, fade(Rgba { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, 0.5).into());
    let (dx, dy) = if upright {
        (sk.snap((w - px(2.0)) / 2.0), sk.snap(px(3.0)))
    } else {
        (sk.snap(px(3.0)), sk.snap((h - px(2.0)) / 2.0))
    };
    q(dx, dy, w - dx * 2.0, h - dy * 2.0, notch.into());
}

/// A slider in its groove and the number it stands at. The groove is lit up to
/// the cap, brighter where the number is `own`, set here and not the house's.
pub fn slider(sk: &Skin, b: Bounds<Pixels>, share: f32, own: bool, words: String, window: &mut Window, cx: &mut App) {
    let g = groove(b);
    let one = sk.border();
    let read = Bounds::new(point(b.right() - sk.snap(px(READ)), b.top()), size(sk.snap(px(READ)), b.size.height));
    // The fill and the lip start exactly inside the snapped outline.
    let track = Bounds::new(point(g.left(), sk.snap(g.center().y - px(4.0))), size(g.size.width, sk.snap(px(8.0))));
    for well in [track, read] {
        window.paint_quad(gpui::quad(well, px(2.0), sk.shade, one, sk.edge, Default::default()));
        let lip = Bounds::new(point(well.origin.x + one, well.origin.y + one), size(well.size.width - one * 2.0, px(2.0)));
        window.paint_quad(fill(lip, Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.7 }));
    }
    let w = sk.snap(px(CAP));
    let x = (g.size.width - w) * share;
    let mut lit = track.inset(one);
    lit.size.width = x + w / 2.0 - one;
    window.paint_quad(fill(lit, sheen(if own { sk.hi } else { sk.hi_dim }, 0.15, 0.2)));
    let h = sk.snap(px(20.0));
    cap(window, Bounds::new(point(g.left() + x, track.center().y - h / 2.0), size(w, h)), sk, sk.ink, true);
    let at = point(read.origin.x + read.size.width - px(6.0), b.center().y);
    print(sk, words, at, if own { sk.hi_bright } else { sk.ink }, TextAlign::Right, window, cx);
}

/// How far along `b` a position is, 0 at the left and top, 1 at the far side,
/// not held to either.
pub fn frac(b: Bounds<Pixels>, at: Point<Pixels>) -> (f64, f64) {
    (
        f32::from(at.x - b.origin.x) as f64 / f32::from(b.size.width).max(1.0) as f64,
        f32::from(at.y - b.origin.y) as f64 / f32::from(b.size.height).max(1.0) as f64,
    )
}
