//! A line of text: the filter, a pasted link. It speaks to the platform's
//! input method, so a Chinese folder name can be typed into it as well as an
//! English one.

use super::Measured;
use std::ops::Range;

use gpui::{
    div, fill, point, prelude::*, size, App, Bounds, ClipboardItem, Context, CursorStyle,
    ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, GlobalElementId, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextRun,
    UTF16Selection, UnderlineStyle, Window,
};

use super::skin::{px, fade, Skin};

pub enum Typed {
    Changed,
    Enter,
    Cancel,
    /// A key this line has no use for and the screen under it might: the
    /// arrows, which still move through a list being filtered.
    Passed(&'static str),
}

pub struct Line {
    focus: FocusHandle,
    pub text: String,
    hint: SharedString,
    sel: Range<usize>,
    back: bool,
    marked: Option<Range<usize>>,
    shaped: Option<ShapedLine>,
    at: Option<Bounds<Pixels>>,
    scroll: Pixels,
    dragging: bool,
}

impl EventEmitter<Typed> for Line {}

impl Line {
    pub fn new(hint: impl Into<SharedString>, cx: &mut Context<Self>) -> Line {
        Line {
            focus: cx.focus_handle(),
            text: String::new(),
            hint: hint.into(),
            sel: 0..0,
            back: false,
            marked: None,
            shaped: None,
            at: None,
            scroll: px(0.0),
            dragging: false,
        }
    }

    pub fn set(&mut self, s: &str, cx: &mut Context<Self>) {
        self.text = s.to_string();
        self.sel = s.len()..s.len();
        self.marked = None;
        cx.notify();
    }

    fn head(&self) -> usize {
        if self.back { self.sel.start } else { self.sel.end }
    }

    fn go(&mut self, to: usize, extend: bool, cx: &mut Context<Self>) {
        if !extend {
            self.sel = to..to;
            self.back = false;
        } else {
            let anchor = if self.back { self.sel.end } else { self.sel.start };
            self.back = to < anchor;
            self.sel = to.min(anchor)..to.max(anchor);
        }
        cx.notify();
    }

    fn step(&self, from: usize, fwd: bool) -> usize {
        if fwd {
            self.text[from..].chars().next().map_or(from, |c| from + c.len_utf8())
        } else {
            self.text[..from].chars().next_back().map_or(from, |c| from - c.len_utf8())
        }
    }

    fn put(&mut self, range: Range<usize>, s: &str, cx: &mut Context<Self>) {
        self.text.replace_range(range.clone(), s);
        let end = range.start + s.len();
        self.sel = end..end;
        self.back = false;
        self.marked = None;
        cx.emit(Typed::Changed);
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The input method has the keys while it is composing, and what AltGr
        // or an accent makes of a key is text although it looks like a shortcut.
        if self.marked.is_some() || e.prefer_character_input {
            return window.prevent_default();
        }
        let m = e.keystroke.modifiers;
        let (ctrl, shift) = (m.control || m.platform, m.shift);
        let sel = self.sel.clone();
        match e.keystroke.key.as_str() {
            "enter" => cx.emit(Typed::Enter),
            "escape" => cx.emit(Typed::Cancel),
            "up" => cx.emit(Typed::Passed("up")),
            "down" => cx.emit(Typed::Passed("down")),
            "pageup" => cx.emit(Typed::Passed("pageup")),
            "pagedown" => cx.emit(Typed::Passed("pagedown")),
            "left" if sel.is_empty() || shift => self.go(self.step(self.head(), false), shift, cx),
            "left" => self.go(sel.start, false, cx),
            "right" if sel.is_empty() || shift => self.go(self.step(self.head(), true), shift, cx),
            "right" => self.go(sel.end, false, cx),
            "home" => self.go(0, shift, cx),
            "end" => self.go(self.text.len(), shift, cx),
            "backspace" => {
                let from = if sel.is_empty() { self.step(sel.start, false) } else { sel.start };
                self.put(from..sel.end, "", cx);
            }
            "delete" => {
                let to = if sel.is_empty() { self.step(sel.end, true) } else { sel.end };
                self.put(sel.start..to, "", cx);
            }
            "a" if ctrl => {
                self.sel = 0..self.text.len();
                self.back = false;
                cx.notify();
            }
            "v" if ctrl => {
                if let Some(s) = super::paste(cx).and_then(|c| c.text()) {
                    self.put(sel, s.replace(['\r', '\n'], " ").trim(), cx);
                }
            }
            k @ ("c" | "x") if ctrl && !sel.is_empty() => {
                super::copy(cx, ClipboardItem::new_string(self.text[sel.clone()].into()));
                if k == "x" {
                    self.put(sel, "", cx);
                }
            }
            // the changes that the screen would take back are not the ones made here
            "z" | "y" if ctrl => {}
            // A letter. The platform hands it over as text once nobody has taken
            // the key, so it goes on, and the hotkeys on the way let it pass.
            k if !ctrl && !m.alt && (k.chars().count() == 1 || k == "space") => {
                return window.prevent_default()
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn index_at(&self, p: Point<Pixels>) -> usize {
        match (&self.at, &self.shaped) {
            (Some(b), Some(l)) if !self.text.is_empty() => l.closest_index_for_x(p.x - b.left() + self.scroll),
            _ => 0,
        }
    }

    fn from16(&self, o: usize) -> usize {
        let mut n = 0;
        for (i, c) in self.text.char_indices() {
            if n >= o {
                return i;
            }
            n += c.len_utf16();
        }
        self.text.len()
    }
    fn to16(&self, o: usize) -> usize {
        self.text[..o].encode_utf16().count()
    }
    fn range16(&self, r: &Range<usize>) -> Range<usize> {
        self.to16(r.start)..self.to16(r.end)
    }
    fn range8(&self, r: &Range<usize>) -> Range<usize> {
        self.from16(r.start)..self.from16(r.end)
    }
}

impl EntityInputHandler for Line {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = self.range8(&r);
        actual.replace(self.range16(&r));
        Some(self.text[r].to_string())
    }
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range16(&self.sel), reversed: self.back })
    }
    fn set_selected_text_range(&mut self, r: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        self.sel = self.range8(&r);
        self.back = false;
        cx.notify();
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range16(r))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = r.map(|r| self.range8(&r)).or(self.marked.clone()).unwrap_or(self.sel.clone());
        self.put(r, s, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = r.map(|r| self.range8(&r)).or(self.marked.clone()).unwrap_or(self.sel.clone());
        self.put(r.clone(), s, cx);
        self.marked = (!s.is_empty()).then(|| r.start..r.start + s.len());
        if let Some(sel) = sel {
            let base = self.to16(r.start);
            let n = s.encode_utf16().count();
            self.sel = self.range8(&(base + sel.start.min(n)..base + sel.end.min(n)));
        }
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        b: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let l = self.shaped.as_ref()?;
        let r = self.range8(&r);
        Some(Bounds::from_corners(
            point(b.left() - self.scroll + l.x_for_index(r.start), b.top()),
            point(b.left() - self.scroll + l.x_for_index(r.end), b.bottom()),
        ))
    }
    fn selection_bounds_for_range(
        &mut self,
        r: Range<usize>,
        b: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(r, b, w, cx).into_iter().collect()
    }
    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to16(self.index_at(p)))
    }
}

/// The line's own drawing: text, selection, caret.
struct Ink {
    line: Entity<Line>,
    sk: Skin,
}

impl Element for Ink {
    type RequestLayoutState = ();
    type PrepaintState = (ShapedLine, PaintQuad, Pixels);

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut st = Style::default();
        st.size.width = gpui::relative(1.0).into();
        st.size.height = window.line_height().into();
        (window.request_layout(st, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        b: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let l = self.line.read(cx);
        let ts = window.text_style();
        let empty = l.text.is_empty();
        let shown: SharedString = if empty { l.hint.clone() } else { l.text.clone().into() };
        let run = |len: usize, under: bool| TextRun {
            len,
            font: ts.font(),
            color: if empty { self.sk.ink_soft.into() } else { ts.color },
            background_color: None,
            underline: under.then(|| UnderlineStyle {
                color: Some(ts.color),
                thickness: px(1.0),
                wavy: false,
            }),
            strikethrough: None,
        };
        let runs: Vec<TextRun> = match l.marked.as_ref().filter(|_| !empty) {
            Some(m) => [run(m.start, false), run(m.end - m.start, true), run(shown.len() - m.end, false)]
                .into_iter()
                .filter(|r| r.len > 0)
                .collect(),
            None => vec![run(shown.len(), false)],
        };
        let shaped =
            window.text_system().shape_line(shown, ts.font_size.to_pixels(window.rem_size()), &runs, None);
        // Reserve the entire caret, even when the last glyph just fits.
        let width = self.sk.snap(px(2.0));
        let room = (b.size.width - width).max(px(0.0));
        let pos = |i: usize| if empty { px(0.0) } else { self.sk.snap(shaped.x_for_index(i)) };
        let head = pos(l.head());
        let scroll = l.scroll.min(pos(l.text.len()) - room).min(head).max(head - room).max(px(0.0));
        let x = |i| b.left() - scroll + pos(i);
        let quad = if l.sel.is_empty() {
            fill(Bounds::new(point(x(l.head()), b.top()), size(width, b.size.height)), self.sk.hi_bright)
        } else {
            let sel = Bounds::from_corners(point(x(l.sel.start), b.top()), point(x(l.sel.end), b.bottom()));
            fill(sel, fade(self.sk.hi, 0.35))
        };
        (shaped, quad, scroll)
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        b: Bounds<Pixels>,
        _: &mut (),
        (shaped, quad, scroll): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.line.read(cx).focus.clone();
        #[cfg(feature = "ui-lab")]
        if focus.is_focused(window) {
            super::lab::INPUT.replace(Some(ElementInputHandler::new(b, self.line.clone())));
        }
        window.handle_input(&focus, ElementInputHandler::new(b, self.line.clone()), cx);
        if focus.is_focused(window) {
            window.paint_quad(quad.clone());
        }
        let h = window.line_height();
        let origin = point(b.left() - *scroll, b.top());
        let _ = shaped.paint(origin, h, gpui::TextAlign::Left, None, window, cx);
        let shaped = shaped.clone();
        self.line.update(cx, |l, _| {
            l.shaped = Some(shaped);
            l.at = Some(b);
            l.scroll = *scroll;
        });
    }
}

impl Focusable for Line {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Line {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sk = Skin::now(window, cx);
        div()
            .measured("line")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|l, e: &MouseDownEvent, window, cx| {
                    window.focus(&l.focus, cx);
                    l.dragging = true;
                    let i = l.index_at(e.position);
                    l.go(i, e.modifiers.shift, cx);
                }),
            )
            .on_mouse_move(cx.listener(|l, e: &MouseMoveEvent, _, cx| {
                if l.dragging && e.pressed_button == Some(MouseButton::Left) {
                    let i = l.index_at(e.position);
                    l.go(i, true, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|l, _, _, _| l.dragging = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|l, _, _, _| l.dragging = false))
            .w_full()
            .overflow_hidden()
            .font_family(sk.sans())
            .text_size(px(13.0))
            .line_height(px(18.0))
            .text_color(sk.ink)
            .child(Ink { line: cx.entity(), sk })
    }
}

#[cfg(feature = "ui-lab")]
include!("lab/input.rs");
