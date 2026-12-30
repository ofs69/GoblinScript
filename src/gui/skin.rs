//! What everything in the window is made of: the palette in real channels, the
//! faces, and the handful of parts -- plate, well, key, lamp, switch --
//! every screen is put together from, on one grid.
//!
//! The parts are things: light falls on them from above. What can be pressed
//! stands out and goes down, what holds something is cut in, and what is on is
//! lit.

pub use gpui::px as raw;
use super::Measured;
use gpui::{
    canvas, div, linear_color_stop, linear_gradient, point, prelude::*, rgb, App, Background, Bounds, BoxShadow, Context, Div, ElementId, FontWeight, KeyDownEvent, PathBuilder,
    Pixels, Rgba, SharedString, Stateful, Window,
};

use std::sync::atomic::{AtomicU32, Ordering};

/// The window's colours: near black to stand on, cyan for what can be
/// done, copper for what is being done or wants somebody, magenta for the other
/// script. Nothing here is green, so that the goblin is.
pub mod paint {
    pub const WELL: u32 = 0x07060f;
    pub const BG: u32 = 0x100e20;
    pub const PANEL: u32 = 0x201c42;
    pub const PANEL2: u32 = 0x3f3878;
    pub const EDGE: u32 = 0x8a82da;
    pub const HI: u32 = 0x36c5e8;
    pub const HI_BRIGHT: u32 = 0x8df1ff;
    pub const HI_DIM: u32 = 0x3f8fce;
    pub const INK: u32 = 0xf7f5ff;
    pub const INK_SOFT: u32 = 0xd0cbf2;
    pub const RIVAL: u32 = 0xff8fd2;
    pub const WARN: u32 = 0xffb13d;
    pub const DANGER: u32 = 0xff9c9c;
    /// A copper bar from its upper edge to its lower one.
    pub const COPPER: [u32; 6] = [0x8a2f7a, 0xe9547f, 0xffb13d, 0xffeaa8, 0xff9045, 0xa83a78];
    /// The face of the name: sky, horizon, ground.
    pub const CHROME: [u32; 7] = [0x36c5e8, 0x8df1ff, 0xffffff, 0x8a5fd0, 0xff4fa0, 0xff9045, 0xffd766];
    /// The sky of the scene from the horizon up: how high, and what it is there.
    pub const NIGHT: [(f32, u32); 4] = [(0.0, 0x3f6fa8), (0.3, 0x1f3a70), (0.7, 0x10183c), (1.0, WELL)];
    /// The moon where it is lit, away from the light, and where it is not. Its
    /// light around it, and on the floor.
    pub const MOON: [u32; 5] = [INK, 0xb9c6e8, 0x24406f, 0x9db8e8, 0xc6d4f2];
    /// The tiles of the floor, the dark ones and the light ones.
    pub const FLOOR: [u32; 2] = [0x060812, 0x1d3358];
    /// How much something is looked at, from not at all.
    pub const RAMP: [u32; 12] = [
        0x07060f, 0x241b5e, 0x43268a, 0x6d2ea6, 0x9b35ac, 0xc93f9f, 0xe9547f, 0xfa6f5c, 0xff9045,
        0xffb13d, 0xffd766, 0xfff6d0,
    ];
    /// A stroke's speed, still to barely possible.
    pub const HEAT: [u32; 5] = [0x7d92ff, 0x36c5e8, 0xf4e06a, 0xff9f3d, 0xff8c8c];
    pub const GOBLIN: u32 = 0x7cc242;
}

/// The grid. Every measure on the window is one of these or a multiple of four,
/// which is what lands on whole pixels at every size it can be drawn at.
pub const PAD: f32 = 12.0;
pub const GAP: f32 = 8.0;
/// Every bar that lies across a screen, the title bar included.
pub const BAR: f32 = 40.0;
/// Everything that is pressed, typed into or chosen from.
pub const CTL: f32 = 28.0;
pub const ROW: f32 = 32.0;
/// The column on the right of every screen, and the picture at its top.
pub const SIDE: f32 = 356.0;
/// As high as a wide picture is across the inside of a side column.
pub const SCREEN: f32 = 188.0;
/// The names in front of a column of controls.
pub const NAME: f32 = 80.0;
/// The whole width inside a side column, and what a name leaves of it. The
/// second holds two, three or four choices of a whole number of units each.
pub const FULL: f32 = SIDE - 2.0 * PAD;
pub const FIELD: f32 = FULL - NAME - GAP;

/// The corner of everything that was cut or cast.
pub const ROUND: f32 = 2.0;

/// How much is left of a control that does nothing right now: plainly off, and
/// still a name one can read.
pub const OFF: f32 = 0.65;

/// How large everything is drawn, over what the system's own scaling asks for.
/// Every measure in these screens is written for a 1080-line display and goes
/// through [`px`]; what is already a place in the window is [`raw`].
static ZOOM: AtomicU32 = AtomicU32::new(0x3f80_0000);

pub fn zoom() -> f32 {
    f32::from_bits(ZOOM.load(Ordering::Relaxed))
}

/// A measure from the design, at the size the window is drawn at.
pub fn px(v: f32) -> Pixels {
    raw(v * zoom())
}

/// The sizes Ctrl+ and Ctrl- walk through.
pub const ZOOMS: [f32; 7] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

/// The size nobody chose: whole steps of the pixel face, by the lines the
/// display has once the system has scaled it.
pub fn natural_zoom(lines: f32) -> f32 {
    ((lines / 1080.0 * 2.0).round() / 2.0).clamp(1.0, 3.0)
}

/// Settle on a size: the one asked for, or as much of it as the window has room
/// to lay the screens out at.
pub fn set_zoom(want: f32, window: &Window) {
    let room = window.viewport_size();
    let fits = (f32::from(room.width) / 960.0).min(f32::from(room.height) / 600.0);
    let z = want.min((fits * 4.0).floor() / 4.0).max(0.75);
    ZOOM.store(z.to_bits(), Ordering::Relaxed);
}

/// The faces are part of the app, so that it looks the same everywhere: IBM
/// Plex for the lettering and Phosphor for the icons, each under the licence
/// next to the files. What they lack -- Chinese, for one -- comes from the
/// system's own.
const FACES: [&[u8]; 5] = [
    include_bytes!("../../assets/font/IBMPlexSans-Regular.ttf"),
    include_bytes!("../../assets/font/IBMPlexSans-Medium.ttf"),
    include_bytes!("../../assets/font/IBMPlexSans-SemiBold.ttf"),
    include_bytes!("../../assets/font/IBMPlexMono-Regular.ttf"),
    include_bytes!("../../assets/font/Phosphor-Bold.ttf"),
];
/// Words.
const SANS: SharedString = SharedString::new_static("IBM Plex Sans");
/// Numbers that stand under one another or run.
const MONO: SharedString = SharedString::new_static("IBM Plex Mono");
/// Windows takes the weight out of a family's name, the others leave it in.
const ICONS: SharedString = SharedString::new_static(if cfg!(windows) { "Phosphor" } else { "Phosphor-Bold" });

pub fn load_faces(cx: &mut App) {
    if let Err(e) = cx.text_system().add_fonts(FACES.map(|f| f.into()).to_vec()) {
        eprintln!("the lettering did not load: {e:#}");
    }
    // no coloured fringes: light letters on a dark ground show them
    cx.set_text_rendering_mode(gpui::TextRenderingMode::Grayscale);
}

#[derive(Clone)]
pub struct Skin {
    pub bg: Rgba,
    pub panel: Rgba,
    pub panel2: Rgba,
    pub edge: Rgba,
    /// The deepest ground: files, pictures, lines.
    pub shade: Rgba,
    pub hi: Rgba,
    pub hi_bright: Rgba,
    pub hi_dim: Rgba,
    pub ink: Rgba,
    pub ink_soft: Rgba,
    pub rival: Rgba,
    pub warn: Rgba,
    pub danger: Rgba,
    /// Whether Tab gets to what is made with this: not behind a dialog.
    pub stops: bool,
    /// Device pixels per logical one.
    scale: f32,
}

/// What a button is for, which is what its colour says.
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Plain,
    /// The one thing this screen is for.
    Go,
    /// Waits for somebody.
    Wants,
    /// Takes something away.
    Danger,
    /// Switched on.
    On,
    /// Does nothing right now, and says so.
    Off,
}

pub fn mix(a: Rgba, b: Rgba, k: f32) -> Rgba {
    let m = |x: f32, y: f32| x + (y - x) * k;
    Rgba { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: m(a.a, b.a) }
}

pub fn fade(c: Rgba, a: f32) -> Rgba {
    Rgba { a: c.a * a, ..c }
}

/// A face with the light on its upper edge.
pub fn sheen(face: Rgba, up: f32, down: f32) -> Background {
    linear_gradient(
        180.0,
        linear_color_stop(mix(face, rgb(0xffffff), up), 0.0),
        linear_color_stop(mix(face, rgb(0x000000), down), 1.0),
    )
}

/// Side of the piece of grain the plates are laid with, in device pixels.
const GRAIN: usize = 192;
/// And how large the picture of it is: a few of them cover a plate.
const PIECE_SIDE: usize = GRAIN * 2;

/// Fine grain over the ground of a large plate, which keeps its gradient from
/// banding and makes metal of it. It lies under everything on the plate.
fn grained() -> impl IntoElement {
    thread_local! {
        static PIECE: std::cell::OnceCell<Option<std::sync::Arc<gpui::RenderImage>>> = const { std::cell::OnceCell::new() };
    }
    canvas(
        |_, _, _| {},
        |b: Bounds<Pixels>, _, window: &mut Window, _| {
            let piece = PIECE.with(|p| {
                p.get_or_init(|| {
                    let at = |i: usize| {
                        let v = super::demo::grain(i % PIECE_SIDE % GRAIN, i / PIECE_SIDE % GRAIN) - 0.5;
                        let c = if v > 0.0 { 255 } else { 0 };
                        [c, c, c, (v.abs() * 2.0 * GRIT * 255.0) as u8]
                    };
                    super::player::picture((0..PIECE_SIDE * PIECE_SIDE).flat_map(at).collect(), PIECE_SIDE, PIECE_SIDE)
                })
                .clone()
            });
            let Some(piece) = piece else { return };
            let side = raw(PIECE_SIDE as f32 / window.scale_factor());
            window.with_content_mask(Some(gpui::ContentMask { bounds: b }), |window| {
                let mut y = b.origin.y;
                while y < b.origin.y + b.size.height {
                    let mut x = b.origin.x;
                    while x < b.origin.x + b.size.width {
                        super::player::paint(window, Bounds::new(point(x, y), gpui::size(side, side)), piece.clone());
                        x += side;
                    }
                    y += side;
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// The most a grain is lighter or darker than its plate.
const GRIT: f32 = 0.07;

/// How far the light and the shade take a key's face from its own colour.
const SHEEN: (f32, f32) = (0.10, 0.16);

fn cast(x: f32, y: f32, blur: f32, c: Rgba) -> BoxShadow {
    BoxShadow::new(px(x), px(y), c.into()).blur_radius(px(blur))
}

/// A key standing out: the light along its top, its own side below it.
fn proud(face: Rgba) -> Vec<BoxShadow> {
    vec![
        cast(0.0, 1.0, 0.0, fade(rgb(0xffffff), 0.28)).inset(),
        cast(0.0, 2.0, 0.0, mix(face, rgb(0x000000), 0.62)),
        cast(0.0, 3.0, 4.0, fade(rgb(0x000000), 0.6)),
    ]
}

/// A key held down: level with the plate, and in the shade of its frame.
fn down() -> Vec<BoxShadow> {
    vec![cast(0.0, 2.0, 3.0, fade(rgb(0x000000), 0.55)).inset()]
}

/// A hole: dark under its upper edge, light on its lower lip.
fn sunk() -> Vec<BoxShadow> {
    vec![
        cast(0.0, 2.0, 4.0, fade(rgb(0x000000), 0.8)).inset(),
        cast(0.0, 1.0, 0.0, fade(rgb(paint::EDGE), 0.35)),
    ]
}

/// What lies over everything else, and its shadow.
pub fn lifted() -> Vec<BoxShadow> {
    vec![cast(0.0, 4.0, 16.0, fade(rgb(0x000000), 0.7))]
}

/// The light a lit part throws on what is around it.
fn glow(c: Rgba, wide: f32) -> BoxShadow {
    cast(0.0, 0.0, wide, fade(c, 0.6))
}

thread_local! {
    static BEHIND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Something lies over the screens and has the keyboard to itself.
pub fn put_behind(yes: bool) {
    BEHIND.set(yes);
}

impl Skin {
    /// The same, for controls Tab does or does not get to.
    pub fn stopping(&self, stops: bool) -> Skin {
        Skin { stops, ..self.clone() }
    }

    /// Something Tab gets to. The ring shows for whoever came by keyboard.
    pub fn reach(&self, d: Stateful<Div>, shade: Vec<BoxShadow>) -> Stateful<Div> {
        // inside its edge, where nothing cuts it off and a bare word stays readable
        let mut ringed = shade;
        ringed.push(cast(0.0, 0.0, 0.0, self.ink).spread_radius(px(2.0)).inset());
        d.tab_index(0).tab_stop(self.stops).focus_visible(move |s| s.shadow(ringed))
            // a click works it and leaves the keys where they were
            .on_mouse_down(gpui::MouseButton::Left, |_, window, _| window.prevent_default())
    }

    pub fn now(window: &Window, _: &App) -> Skin {
        Self::for_scale(window.scale_factor())
    }

    fn for_scale(scale: f32) -> Skin {
        Skin {
            bg: rgb(paint::BG),
            panel: rgb(paint::PANEL),
            panel2: rgb(paint::PANEL2),
            edge: rgb(paint::EDGE),
            shade: rgb(paint::WELL),
            hi: rgb(paint::HI),
            hi_bright: rgb(paint::HI_BRIGHT),
            hi_dim: rgb(paint::HI_DIM),
            ink: rgb(paint::INK),
            ink_soft: rgb(paint::INK_SOFT),
            rival: rgb(paint::RIVAL),
            warn: rgb(paint::WARN),
            danger: rgb(paint::DANGER),
            stops: !BEHIND.get(),
            scale: scale.max(0.5),
        }
    }

    /// One device pixel.
    pub fn hair(&self) -> Pixels {
        raw(1.0 / self.scale)
    }

    /// Match GPUI's layout and quad edges. A half pixel rounds toward zero.
    pub fn snap(&self, distance: Pixels) -> Pixels {
        let d = f32::from(distance) * self.scale;
        raw((d.abs() - 0.5).ceil().copysign(d) / self.scale)
    }

    /// The painted width of border_1(), including its one-device-pixel minimum.
    pub fn border(&self) -> Pixels {
        self.snap(raw(1.0)).max(self.hair())
    }

    /// Leave this much room including the border. Layout rounds the two
    /// independently, so subtract the border only after snapping both.
    pub fn padding_inside(&self, inset: f32) -> Pixels {
        (self.snap(px(inset)) - self.border()).max(raw(0.0))
    }

    fn set(&self, face: SharedString, s: SharedString, size: f32, line: f32) -> Div {
        div().font_family(face).text_size(px(size)).line_height(px(line)).flex_none().whitespace_nowrap().child(s)
    }

    /// A word in whatever ink is around it.
    pub fn plain(&self, s: impl Into<SharedString>) -> Div {
        self.set(SANS, s.into(), 13.0, 18.0).font_weight(FontWeight::MEDIUM)
    }

    /// An icon in whatever ink is around it, as wide as it is high.
    pub fn icon(&self, i: Icon) -> Div {
        self.set(ICONS, SharedString::new_static(i.glyph()), 16.0, 18.0).w(px(16.0))
    }

    /// Buttons, tabs, headings.
    pub fn title(&self, s: impl Into<SharedString>) -> Div {
        self.plain(s).text_color(self.ink)
    }

    /// Small print: names of controls, units, column heads.
    pub fn label(&self, s: impl Into<SharedString>) -> Div {
        self.set(SANS, s.into(), 12.0, 16.0).text_color(self.ink_soft)
    }

    /// File names, and anything else that is content.
    pub fn text(&self, s: impl Into<SharedString>) -> Div {
        self.set(SANS, s.into(), 13.0, 18.0).flex_shrink(1.0).text_color(self.ink)
    }

    /// Sentences, wrapped.
    pub fn prose(&self, s: impl Into<SharedString>) -> Div {
        self.text(s).whitespace_normal().text_color(self.ink_soft)
    }

    /// A number in a column.
    pub fn number(&self, s: impl Into<SharedString>) -> Div {
        self.set(MONO, s.into(), 12.0, 18.0).text_color(self.ink)
    }

    /// A reading meant to be seen from across the desk.
    pub fn digits(&self, s: impl Into<SharedString>, want: f32) -> Div {
        self.set(MONO, s.into(), want, want * 1.2).text_color(self.hi_bright)
    }

    pub fn sans(&self) -> SharedString {
        SANS
    }

    /// The face and size of a number painted on a canvas.
    pub fn face(&self) -> (gpui::Font, Pixels) {
        (gpui::font(MONO), px(11.5))
    }

    /// The face of words painted by hand.
    pub fn words_face(&self) -> (gpui::Font, Pixels) {
        (gpui::font(SANS), px(12.0))
    }

    /// A plate: metal the controls are set in, with the light on its upper edge.
    pub fn plate(&self) -> Div {
        div().relative().bg(sheen(self.panel, 0.05, 0.12)).shadow(vec![
            cast(0.0, 1.0, 0.0, fade(self.edge, 0.45)).inset(),
            cast(0.0, -1.0, 0.0, fade(rgb(0x000000), 0.6)).inset(),
        ])
        .child(grained())
    }

    /// A plate with the scene around it, which casts a shadow on it.
    pub fn slab(&self) -> Div {
        div().relative().overflow_hidden().rounded(px(ROUND)).border_1().border_color(mix(self.panel, self.edge, 0.55))
            .bg(sheen(self.panel, 0.05, 0.12))
            .shadow(lifted())
            .child(grained())
    }

    /// A slab in the side column. Its border is part of its padding, so that it is
    /// `FULL` wide inside, and what is as wide as that is not cut off.
    pub fn side_slab(&self) -> Div {
        self.slab().occlude().p(self.padding_inside(PAD))
    }

    /// A narrow raised rim to carry a recessed list above the screen.
    pub fn popup_frame(&self) -> Div {
        let mut shade = proud(self.panel2);
        shade.extend(lifted());
        div().relative().occlude().p(px(3.0)).rounded(px(ROUND))
            .bg(sheen(self.panel2, 0.05, 0.12)).shadow(shade)
            .child(grained())
    }

    /// Where content lies: files, pictures, lines.
    pub fn well(&self) -> Div {
        div().relative().bg(self.shade)
    }

    /// A well cut into a plate, with its edges showing.
    pub fn slot(&self) -> Div {
        self.well().rounded(px(ROUND)).border_1().border_color(self.edge).shadow(sunk())
    }

    /// A seam between two parts of one plate.
    pub fn seam(&self) -> Div {
        div().flex_none().w_full().h(raw(2.0)).bg(linear_gradient(
            180.0,
            linear_color_stop(rgb(0x000000), 0.5),
            linear_color_stop(fade(self.edge, 0.6), 0.5),
        ))
    }

    pub fn button(&self, id: impl Into<ElementId>, s: impl Into<Words>, tone: Tone) -> Stateful<Div> {
        let button = self.press(id, tone).h(px(CTL)).px(px(PAD)).text_color(self.on(tone));
        self.named_button(button, s.into())
    }

    /// A button that is one sign: all of them the same width.
    pub fn sign(&self, id: impl Into<ElementId>, s: impl Into<Sign>, tone: Tone) -> Stateful<Div> {
        let b = self.press(id, tone).w(px(BAR)).h(px(CTL)).justify_center();
        match s.into() {
            Sign::Mark(m) => b.child(mark(m, self.on(tone))),
            Sign::Icon(i) => b.child(self.icon(i).text_color(self.on(tone))),
        }
    }

    /// One of a row of things that can be done, each by its icon alone: what it
    /// is belongs in its tooltip.
    pub fn tool(&self, id: impl Into<ElementId>, i: Icon) -> Stateful<Div> {
        let (hot, ground) = (self.ink, self.panel2);
        self.reach(div().measured(id), Vec::new())
            .flex().flex_none().items_center().justify_center().w(px(CTL)).h(px(CTL)).cursor_pointer().rounded(px(ROUND))
            .text_color(self.ink_soft)
            .hover(move |d| d.bg(ground).text_color(hot))
            .active(move |d| d.bg(ground).shadow(down()))
            .child(self.icon(i))
    }

    /// What something is, by its icon first.
    pub fn told(&self, i: Icon, s: impl Into<SharedString>, ink: Rgba) -> Div {
        div().flex().items_center().gap(px(GAP)).text_color(ink)
            .child(self.icon(i))
            .child(self.text(s).text_color(ink).min_w_0().overflow_hidden().text_ellipsis())
    }

    /// The one thing a side column ends in, as wide as the column.
    pub fn main(&self, id: impl Into<ElementId>, s: impl Into<Words>, tone: Tone) -> Stateful<Div> {
        let button = self.press(id, tone).h(px(36.0)).w_full().justify_center().text_color(self.on(tone));
        self.named_button(button, s.into())
    }

    fn named_button(&self, button: Stateful<Div>, words: Words) -> Stateful<Div> {
        button.role(gpui::Role::Button).aria_label(words.1.clone()).children(self.words(words))
    }

    /// What a control says, its icon first.
    fn words(&self, s: impl Into<Words>) -> Vec<Div> {
        let Words(icon, s) = s.into();
        icon.map(|i| self.icon(i)).into_iter().chain([self.plain(s)]).collect()
    }

    /// Ink that reads on a button of that tone.
    fn on(&self, tone: Tone) -> Rgba {
        match tone {
            Tone::Go | Tone::On | Tone::Wants => self.shade,
            Tone::Danger => self.danger,
            Tone::Plain => self.ink,
            Tone::Off => mix(self.panel, self.ink_soft, OFF),
        }
    }

    /// The button's body, for one that holds more than a word.
    pub fn press(&self, id: impl Into<ElementId>, tone: Tone) -> Stateful<Div> {
        let face = match tone {
            Tone::Go => self.hi_bright,
            Tone::On => self.hi,
            Tone::Wants => self.warn,
            _ => self.panel2,
        };
        if tone == Tone::Off {
            return div().measured(id).relative().flex().flex_none().items_center().gap(px(GAP)).rounded(px(ROUND))
                .bg(mix(self.panel, self.panel2, 0.35)).border_1().border_color(mix(self.panel, self.edge, OFF));
        }
        let lit = matches!(tone, Tone::Go | Tone::On | Tone::Wants);
        let edge = if lit { face } else { self.edge };
        let (hot, held) = (mix(face, rgb(0xffffff), 0.10), mix(face, self.shade, if lit { 0.18 } else { 0.4 }));
        let mut shade = proud(face);
        if lit {
            shade.push(glow(face, 8.0));
        }
        self.reach(div().measured(id), shade.clone())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(GAP))
            .cursor_pointer()
            .rounded(px(ROUND))
            .bg(sheen(face, SHEEN.0, SHEEN.1))
            .border_1()
            .border_color(edge)
            .shadow(shade)
            .hover(move |s| s.bg(sheen(hot, SHEEN.0, SHEEN.1)))
            .active(move |s| s.bg(held).shadow(down()).top(px(1.0)))
    }

    /// The key stays down for as long as its list is open.
    pub fn dropdown(&self, id: &'static str, open: bool) -> Stateful<Div> {
        if !open {
            return self.press(id, Tone::Plain);
        }
        self.reach(div().measured(id), down())
            .relative().top(px(1.0)).flex().items_center().gap(px(GAP)).cursor_pointer()
            .rounded(px(ROUND)).border_1().border_color(self.edge)
            .bg(mix(self.panel2, self.shade, 0.4)).shadow(down())
    }

    /// A part of a list's row that is pressed by itself: it goes down like a key.
    pub fn row_key(&self, id: impl Into<ElementId>) -> Stateful<Div> {
        let held = mix(self.panel2, self.shade, 0.4);
        self.reach(div().measured(id), Vec::new()).h_full().flex().items_center().cursor_pointer().rounded(px(1.0))
            .active(move |s| s.bg(held).shadow(down()))
    }

    /// The row that is chosen: a key standing out of the list's well.
    pub fn chosen(&self, row: Stateful<Div>) -> Stateful<Div> {
        row.rounded(px(1.0)).bg(sheen(self.panel2, SHEEN.0, SHEEN.1))
            .shadow(vec![cast(0.0, 1.0, 0.0, fade(rgb(0xffffff), 0.28)).inset()])
    }

    /// A button that does not ask to be pressed: the way back, the second
    /// thought, the thing one looks for only when it is wanted.
    pub fn quiet(&self, id: impl Into<ElementId>, s: impl Into<Words>) -> Stateful<Div> {
        let (hot, ground) = (self.ink, self.panel2);
        let button = self.reach(div().measured(id), Vec::new())
            .flex()
            .flex_none()
            .items_center()
            .h(px(CTL))
            .px(px(GAP))
            .cursor_pointer()
            .rounded(px(ROUND))
            .text_color(self.ink_soft)
            .hover(move |d| d.bg(ground).text_color(hot))
            .active(move |d| d.bg(ground).shadow(down()))
            .gap(px(GAP));
        self.named_button(button, s.into())
    }

    /// The front of a drawer, as wide as its column: what is in it, and whether
    /// it is out.
    pub fn fold(&self, id: impl Into<ElementId>, s: impl Into<SharedString>, open: bool) -> Stateful<Div> {
        self.press(id, Tone::Plain).w_full().h(px(CTL)).px(px(PAD)).justify_between()
            .child(self.title(s))
            .child(mark(if open { Mark::Down } else { Mark::Shut }, self.hi))
    }

    /// One of a few, all of them in sight and the one in force lit. The row is
    /// `wide`, or as wide as it needs; its choices are all the same width, and
    /// go over several lines where one does not hold them.
    pub fn choice<V: 'static, K: Clone + 'static>(
        &self,
        id: &str,
        wide: Option<f32>,
        opts: impl IntoIterator<Item = (K, SharedString)>,
        on: Option<usize>,
        cx: &Context<V>,
        pick: impl Fn(&mut V, K, &mut Window, &mut Context<V>) + Clone + 'static,
    ) -> Stateful<Div> {
        let opts: Vec<(K, SharedString)> = opts.into_iter().collect();
        let longest = opts.iter().map(|o| breadth(&o.1)).fold(0.0, f32::max);
        let wide = wide.unwrap_or(opts.len() as f32 * (longest + 2.0 * GAP) + 4.0);
        let cols = columns(opts.len(), longest, wide - 4.0);
        let rows = opts.len().div_ceil(cols).max(1);
        // Keep the outside as tall as the neighbouring controls. A grid
        // divides the remaining device pixels after the rim has been laid out.
        let height = CTL + (rows - 1) as f32 * (CTL - 4.0);
        // one stop for all of it, and the arrows go from one to the next
        let (keys, turn): (Vec<K>, _) = (opts.iter().map(|o| o.0.clone()).collect(), pick.clone());
        let mut row = self.reach(self.slot().measured(SharedString::from(id.to_string())), sunk())
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, window, cx| {
                let to = match (e.keystroke.key.as_str(), on) {
                    ("left", Some(i)) => i.checked_sub(1),
                    ("right", Some(i)) => Some(i + 1),
                    ("left" | "right", None) => Some(0),
                    _ => return,
                };
                if e.keystroke.modifiers.modified() {
                    return;
                }
                if let Some(k) = to.and_then(|i| keys.get(i)) {
                    turn(v, k.clone(), window, cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .grid().grid_cols(cols as u16).grid_rows(rows as u16)
            .flex_none().w(px(wide)).h(px(height)).p(self.padding_inside(2.0));
        for (i, (k, words)) in opts.into_iter().enumerate() {
            let (lit, pick, hot) = (on == Some(i), pick.clone(), self.panel2);
            row = row.child(
                div()
                    .measured(SharedString::from(format!("{id}-{i}")))
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .rounded(px(1.0))
                    // the one in force is a key with a light in it
                    .when(lit, |d| d.bg(sheen(self.hi, SHEEN.0, SHEEN.1)).shadow(vec![cast(0.0, 1.0, 0.0, fade(rgb(0xffffff), 0.4)).inset(), glow(self.hi, 6.0)]))
                    .when(!lit, |d| d.hover(move |s| s.bg(hot)).active(move |s| s.bg(hot).shadow(down())))
                    .child(self.label(words).text_color(if lit { self.shade } else { self.ink }))
                    .on_click(cx.listener(move |v, _, window, cx| {
                        pick(v, k.clone(), window, cx);
                        cx.notify();
                    })),
            );
        }
        row
    }

    /// The row the keys act on: its ground, and a mark at its edge that does not
    /// depend on telling two dark grounds apart.
    pub fn here(&self, row: Stateful<Div>) -> Stateful<Div> {
        row.relative().bg(sheen(self.panel2, 0.04, 0.12))
            .child(div().absolute().left_0().top_0().bottom_0().w(px(3.0)).bg(self.hi_bright))
    }

    /// The box in front of what is on or off, and in front of what is picked.
    pub fn tick(&self, on: bool) -> Div {
        self.tick_mark(on.then_some(Mark::Tick))
    }

    pub fn tick_mark(&self, glyph: Option<Mark>) -> Div {
        let on = glyph.is_some();
        div().flex_none().w(px(16.0)).h(px(16.0)).flex().items_center().justify_center()
            .border_1()
            .rounded(px(ROUND))
            .border_color(if on { self.hi } else { self.ink_soft })
            .bg(if on { sheen(self.hi, SHEEN.0, SHEEN.1) } else { self.shade.into() })
            .shadow(if on { vec![glow(self.hi, 6.0)] } else { sunk() })
            .children(glyph.map(|m| mark(m, self.shade)))
    }

    /// A switch, by its name.
    pub fn check(&self, id: impl Into<ElementId>, s: impl Into<Words>, on: bool) -> Stateful<Div> {
        let hot = self.hi_bright;
        self.reach(div().measured(id), Vec::new()).flex().flex_none().items_center().gap(px(GAP)).h(px(CTL)).cursor_pointer()
            .rounded(px(ROUND))
            .text_color(self.ink)
            .hover(move |d| d.text_color(hot))
            .child(self.tick(on))
            .children(self.words(s))
    }

    /// A key, as it is printed on the keyboard.
    pub fn cap(&self, key: impl Into<SharedString>) -> Div {
        div()
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .h(px(20.0))
            .px(px(5.0))
            .rounded(px(ROUND))
            .bg(sheen(self.panel2, SHEEN.0, SHEEN.1))
            .border_1()
            .border_color(self.edge)
            .shadow(proud(self.panel2))
            .child(self.label(key).text_color(self.hi_bright))
    }

    /// A lamp: lit, or the dark of one that is not.
    pub fn lamp(&self, c: Rgba, on: bool) -> Div {
        div()
            .flex_none()
            .w(px(8.0))
            .h(px(8.0))
            .rounded_full()
            .border_1()
            .border_color(if on { c } else { self.edge })
            .bg(if on { sheen(c, 0.5, 0.0) } else { mix(self.shade, c, 0.18).into() })
            .shadow(if on { vec![glow(c, 6.0)] } else { sunk() })
    }

    pub fn bold(&self, d: Div) -> Div {
        d.font_weight(FontWeight::SEMIBOLD)
    }
}

/// One thing a screen can do, whichever way it was asked for: the list of
/// keys, the button and the keyboard all name the same command, so none of them can
/// offer something the others do not know.
#[derive(Clone, Copy)]
pub struct Cmd {
    pub id: &'static str,
    /// The strokes that run it; the first is the one that is shown.
    pub keys: &'static [&'static str],
    /// Its catalog key. Empty: it works and the list leaves it out.
    pub label: &'static str,
}

pub const fn cmd(id: &'static str, keys: &'static [&'static str], label: &'static str) -> Cmd {
    Cmd { id, keys, label }
}

/// A key press as the command tables spell it: `s`, `shift-left`, `ctrl-z`.
/// Shift is spelled out only where the key itself does not already show it.
pub fn stroke(e: &KeyDownEvent) -> String {
    let k = &e.keystroke;
    let m = &k.modifiers;
    // what a layout types for a key wins over the key's own name, so `+` and
    // `/` are where that keyboard has them
    let typed = k.key_char.as_deref().filter(|c| {
        c.chars().count() == 1 && c.chars().all(|c| c.is_ascii_punctuation())
    });
    // with AltGr, which Windows reports as Ctrl and Alt
    if let Some(c) = typed.filter(|_| e.prefer_character_input) {
        return c.into();
    }
    let mut s = String::new();
    if m.control || m.platform {
        s.push_str("ctrl-");
    }
    if m.alt {
        s.push_str("alt-");
    }
    match typed {
        Some(c) if !m.control && !m.alt => s.push_str(c),
        _ => {
            if m.shift {
                s.push_str("shift-");
            }
            s.push_str(&k.key.to_lowercase());
        }
    }
    s
}

pub fn find(cmds: &[Cmd], stroke: &str) -> Option<&'static str> {
    cmds.iter().find(|c| c.keys.contains(&stroke)).map(|c| c.id)
}

/// How a stroke is printed on a key cap.
pub fn printed(key: &str) -> String {
    // the minus key is spelled with the sign that joins the others
    let (held, key) = match key.strip_suffix("--") {
        Some(held) => (format!("{held}-"), "-"),
        None => key.rsplit_once('-').filter(|k| !k.1.is_empty()).map_or((String::new(), key), |(h, k)| (format!("{h}-"), k)),
    };
    held.split('-')
        .filter(|p| !p.is_empty())
        .chain([key])
        .map(|p| match p {
            "left" => "←".into(),
            "right" => "→".into(),
            "up" => "↑".into(),
            "down" => "↓".into(),
            "space" => crate::t!("key.space").to_string(),
            "enter" => crate::t!("key.enter").to_string(),
            "escape" => crate::t!("key.esc").to_string(),
            "ctrl" => "Ctrl".into(),
            "shift" => "Shift".into(),
            "alt" => "Alt".into(),
            "delete" => "Del".into(),
            "backspace" => "Bksp".into(),
            "home" => "Home".into(),
            "end" => "End".into(),
            "tab" => "Tab".into(),
            "pageup" => "PgUp".into(),
            "pagedown" => "PgDn".into(),
            p => p.to_uppercase(),
        })
        .collect::<Vec<String>>()
        .join("+")
}

/// The icons, by what they stand for here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Icon {
    Split,
    Join,
    Undo,
    Aim,
    Again,
    Ask,
    Back,
    Broom,
    Check,
    Clock,
    Copy,
    Crop,
    Disk,
    Done,
    Download,
    Edit,
    End,
    Eye,
    Hidden,
    Failed,
    Film,
    Filter,
    Folder,
    Gear,
    Globe,
    Hand,
    Info,
    Keys,
    Link,
    Lock,
    Log,
    Loud,
    Music,
    Mute,
    Next,
    Onward,
    Pause,
    Play,
    Queue,
    Repeat,
    Ride,
    Robot,
    Scan,
    Screen,
    Shots,
    Size,
    Start,
    Stop,
    Swap,
    Trash,
    Unknown,
    Vr,
    Wand,
    Whole,
}

/// The face of a button that is one sign.
pub enum Sign {
    Mark(Mark),
    Icon(Icon),
}

impl From<Mark> for Sign {
    fn from(m: Mark) -> Sign {
        Sign::Mark(m)
    }
}

impl From<Icon> for Sign {
    fn from(i: Icon) -> Sign {
        Sign::Icon(i)
    }
}

impl Icon {
    /// Where it sits in the icon face.
    const fn glyph(self) -> &'static str {
        match self {
            Icon::Split => "\u{eae0}",
            Icon::Join => "\u{ed3e}",
            Icon::Undo => "\u{e08a}",
            Icon::Aim => "\u{e1d6}",
            Icon::Again => "\u{e036}",
            Icon::Ask => "\u{e3e8}",
            Icon::Back => "\u{e038}",
            Icon::Broom => "\u{ec54}",
            Icon::Check => "\u{e182}",
            Icon::Clock => "\u{e19a}",
            Icon::Copy => "\u{e1ca}",
            Icon::Crop => "\u{e1d4}",
            Icon::Disk => "\u{e29e}",
            Icon::Done => "\u{e184}",
            Icon::Download => "\u{e20c}",
            Icon::Edit => "\u{e3b4}",
            Icon::End => "\u{e064}",
            Icon::Eye => "\u{e220}",
            Icon::Hidden => "\u{e224}",
            Icon::Failed => "\u{e4f8}",
            Icon::Film => "\u{e792}",
            Icon::Filter => "\u{e30c}",
            Icon::Folder => "\u{e256}",
            Icon::Gear => "\u{e272}",
            Icon::Globe => "\u{e288}",
            Icon::Hand => "\u{e298}",
            Icon::Info => "\u{e2ce}",
            Icon::Keys => "\u{e2d8}",
            Icon::Link => "\u{e2e2}",
            Icon::Lock => "\u{e308}",
            Icon::Log => "\u{e23a}",
            Icon::Loud => "\u{e44a}",
            Icon::Music => "\u{e33c}",
            Icon::Mute => "\u{e45a}",
            Icon::Next => "\u{e5a6}",
            Icon::Onward => "\u{e06c}",
            Icon::Pause => "\u{e39e}",
            Icon::Play => "\u{e3d0}",
            Icon::Queue => "\u{eadc}",
            Icon::Repeat => "\u{e3f6}",
            Icon::Ride => "\u{e3fe}",
            Icon::Robot => "\u{e762}",
            Icon::Scan => "\u{ebb6}",
            Icon::Screen => "\u{e32e}",
            Icon::Shots => "\u{e466}",
            Icon::Size => "\u{e6ee}",
            Icon::Start => "\u{e062}",
            Icon::Stop => "\u{e46c}",
            Icon::Swap => "\u{e83c}",
            Icon::Trash => "\u{e4a6}",
            Icon::Unknown => "\u{e23a}",
            Icon::Vr => "\u{e7b8}",
            Icon::Wand => "\u{e6b6}",
            Icon::Whole => "\u{e0a0}",
        }
    }
}

/// What a control says: words, or an icon and words.
pub struct Words(Option<Icon>, SharedString);

impl From<&'static str> for Words {
    fn from(s: &'static str) -> Words {
        Words(None, s.into())
    }
}

impl From<String> for Words {
    fn from(s: String) -> Words {
        Words(None, s.into())
    }
}

impl<S: Into<SharedString>> From<(Icon, S)> for Words {
    fn from((i, s): (Icon, S)) -> Words {
        Words(Some(i), s.into())
    }
}

/// The signs on buttons, drawn rather than set: no face has all of them, and
/// none has them in the middle of the line.
#[derive(Clone, Copy, PartialEq)]
pub enum Mark {
    Left,
    Right,
    /// Two of them.
    Back,
    Forward,
    Up,
    Down,
    /// A drawer that is in; [`Down`](Mark::Down) is one that is out.
    Shut,
    Stop,
    Less,
    More,
    Tick,
    Minimise,
    Maximise,
    Restore,
    Close,
}

/// A sign, 12 by 12.
pub fn mark(m: Mark, ink: Rgba) -> impl IntoElement {
    draw(m, Some(ink))
}

/// The same in whatever ink is around it.
pub fn plain_mark(m: Mark) -> impl IntoElement {
    draw(m, None)
}

fn draw(m: Mark, ink: Option<Rgba>) -> impl IntoElement {
    // corners on the 12 by 12, one outline after the other
    let shapes: &[&[(f32, f32)]] = match m {
        Mark::Left => &[&[(9.0, 1.0), (9.0, 11.0), (2.0, 6.0)]],
        Mark::Right => &[&[(3.0, 1.0), (10.0, 6.0), (3.0, 11.0)]],
        Mark::Back => &[&[(6.0, 1.5), (6.0, 10.5), (0.0, 6.0)], &[(12.0, 1.5), (12.0, 10.5), (6.0, 6.0)]],
        Mark::Forward => &[&[(0.0, 1.5), (6.0, 6.0), (0.0, 10.5)], &[(6.0, 1.5), (12.0, 6.0), (6.0, 10.5)]],
        Mark::Up => &[&[(2.0, 8.5), (6.0, 3.5), (10.0, 8.5)]],
        Mark::Down => &[&[(2.0, 3.5), (10.0, 3.5), (6.0, 8.5)]],
        Mark::Shut => &[&[(3.5, 2.0), (8.5, 6.0), (3.5, 10.0)]],
        Mark::Stop => &[&[(2.0, 2.0), (10.0, 2.0), (10.0, 10.0), (2.0, 10.0)]],
        Mark::Less => &[&[(2.0, 5.25), (10.0, 5.25), (10.0, 6.75), (2.0, 6.75)]],
        Mark::More => &[
            &[(2.0, 5.25), (10.0, 5.25), (10.0, 6.75), (2.0, 6.75)],
            &[(5.25, 2.0), (6.75, 2.0), (6.75, 10.0), (5.25, 10.0)],
        ],
        Mark::Tick => &[&[(1.5, 6.0), (2.6, 4.9), (4.9, 7.2), (9.4, 2.7), (10.5, 3.8), (4.9, 9.4)]],
        Mark::Minimise => &[&[(1.0, 5.5), (11.0, 5.5), (11.0, 6.5), (1.0, 6.5)]],
        // an outline is what lies between two boxes: out along one, back along
        // the other
        Mark::Maximise => &[&[
            (1.0, 1.0), (11.0, 1.0), (11.0, 11.0), (1.0, 11.0), (1.0, 1.0),
            (2.0, 2.0), (2.0, 10.0), (10.0, 10.0), (10.0, 2.0), (2.0, 2.0),
        ]],
        Mark::Restore => &[
            &[
                (1.0, 3.0), (9.0, 3.0), (9.0, 11.0), (1.0, 11.0), (1.0, 3.0),
                (2.0, 4.0), (2.0, 10.0), (8.0, 10.0), (8.0, 4.0), (2.0, 4.0),
            ],
            &[(3.0, 1.0), (11.0, 1.0), (11.0, 9.0), (10.0, 9.0), (10.0, 2.0), (3.0, 2.0)],
        ],
        Mark::Close => &[
            &[(1.0, 1.8), (1.8, 1.0), (11.0, 10.2), (10.2, 11.0)],
            &[(10.2, 1.0), (11.0, 1.8), (1.8, 11.0), (1.0, 10.2)],
        ],
    };
    canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, _, window: &mut Window, _| {
            let ink: gpui::Hsla = ink.map_or_else(|| window.text_style().color, |c| c.into());
            for corners in shapes {
                let mut p = PathBuilder::fill();
                for (i, (x, y)) in corners.iter().enumerate() {
                    let at = b.origin + point(px(*x), px(*y));
                    if i == 0 { p.move_to(at) } else { p.line_to(at) }
                }
                p.close();
                if let Ok(p) = p.build() {
                    window.paint_path(p, ink);
                }
            }
        },
    )
    .flex_none()
    .w(px(12.0))
    .h(px(12.0))
}

/// At most how wide a label is: a letter takes 7 units, and one of the scripts
/// that are written in squares takes 12.
fn breadth(s: &str) -> f32 {
    s.chars().map(|c| if c < '\u{2e80}' { 7.0 } else { 12.0 }).sum()
}

/// How many choices go side by side in `room`: all of them, or as many as fit
/// so that every line is full if that can be done.
fn columns(n: usize, longest: f32, room: f32) -> usize {
    let fit = ((room / (longest + 4.0)) as usize).clamp(1, n.max(1));
    (2..=fit).rev().find(|c| n.is_multiple_of(*c)).unwrap_or(fit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_typed_with_altgr_is_the_hotkey_of_that_sign() {
        let press = |key: &str, typed: Option<&str>, altgr: bool| {
            stroke(&KeyDownEvent {
                keystroke: gpui::Keystroke {
                    modifiers: gpui::Modifiers { control: true, alt: altgr, ..Default::default() },
                    key: key.into(),
                    key_char: typed.map(Into::into),
                },
                is_held: false,
                prefer_character_input: altgr,
            })
        };
        assert_eq!(press("8", Some("["), true), "[");
        assert_eq!(press("q", Some("@"), true), "@");
        // a letter made with it is on no hotkey
        assert_eq!(press("a", Some("ą"), true), "ctrl-alt-a");
        assert_eq!(press("z", None, false), "ctrl-z");
    }

    /// WCAG's contrast ratio, 1 to 21.
    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let light = |c: Rgba| {
            let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b) + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    /// Body text and the words on a lit button read at 7, other text at 4.5, a
    /// control and a line at 3: on every ground they are
    /// put on, switched off included.
    #[test]
    fn everything_stands_out_from_what_it_lies_on() {
        use paint::*;
        let grounds = [("well", WELL), ("bg", BG), ("panel", PANEL), ("panel2", PANEL2)];
        let mut weak = Vec::new();
        let mut need = |what: String, got: f32, least: f32| {
            if got < least {
                weak.push(format!("{what}: {got:.2} of {least}"));
            }
        };
        let words = [("ink", INK), ("soft", INK_SOFT), ("hi", HI), ("bright", HI_BRIGHT), ("rival", RIVAL), ("warn", WARN), ("danger", DANGER)];
        for (on, g) in grounds {
            for (name, c) in words {
                need(format!("{name} on {on}"), contrast(rgb(c), rgb(g)), if c == INK { 7.0 } else { 4.5 });
            }
            for v in [120.0, 200.0, 300.0, 400.0, 600.0] {
                need(format!("speed {v} on {on}"), contrast(super::super::bench::heat(v), rgb(g)), 4.5);
            }
            need(format!("the other script on {on}"), contrast(mix(rgb(g), rgb(INK_SOFT), 0.8), rgb(g)), 4.5);
        }
        for (on, g) in &grounds[..3] {
            need(format!("an outline on {on}"), contrast(rgb(EDGE), rgb(*g)), 3.0);
            need(format!("a still line on {on}"), contrast(rgb(HEAT[0]), rgb(*g)), 3.0);
            need(format!("a bar on {on}"), contrast(mix(rgb(WELL), rgb(HI_DIM), 0.8), rgb(*g)), 3.0);
        }
        for (name, face) in [("go", HI_BRIGHT), ("on", HI), ("wants you", WARN), ("close", DANGER)] {
            need(format!("the word on {name}"), contrast(rgb(WELL), rgb(face)), 7.0);
        }
        for (name, c, k) in [("the house's", HI_DIM, 0.8), ("one's own", HI, 0.55)] {
            need(format!("a number over {name} bar"), contrast(rgb(INK), mix(rgb(WELL), rgb(c), k)), 4.5);
        }
        // a switched-off control is drawn thinner, ground and all
        let off = |c: u32| mix(rgb(PANEL), rgb(c), OFF);
        need("a name switched off".into(), contrast(off(INK_SOFT), rgb(PANEL)), 4.5);
        need("a button switched off".into(), contrast(off(INK), off(PANEL2)), 4.5);
        need("a choice switched off".into(), contrast(off(INK), off(WELL)), 4.5);
        assert!(weak.is_empty(), "{weak:#?}");
    }

    #[test]
    fn keys_print_the_way_keyboards_name_them() {
        assert_eq!(printed("s"), "S");
        assert_eq!(printed("shift-left"), "Shift+←");
        assert_eq!(printed("ctrl-z"), "Ctrl+Z");
        assert_eq!(printed("f5"), "F5");
        assert_eq!(printed("ctrl--"), "Ctrl+-");
        assert_eq!(printed("ctrl-="), "Ctrl+=");
        assert_eq!(printed("-"), "-");
    }

    /// What is looked at more is never darker.
    #[test]
    fn the_ramp_only_climbs() {
        let up = |w: &[u32]| contrast(rgb(w[0]), rgb(0)) < contrast(rgb(w[1]), rgb(0));
        assert!(paint::RAMP.windows(2).all(up));
    }

    // Four at a time is what comes out whole at every size but the smallest
    // steps between.
    #[test]
    fn the_grid_lands_on_whole_pixels() {
        for m in [PAD, GAP, BAR, CTL, ROW, SIDE, SCREEN] {
            for z in ZOOMS {
                assert_eq!((m * z).fract(), 0.0, "{m} at {z}");
            }
        }
    }

    #[test]
    fn a_border_and_its_padding_land_on_the_same_pixel_as_the_inset() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let sk = Skin::for_scale(scale);
            for inset in [2.0, PAD, 24.0] {
                let inside = sk.border() + sk.padding_inside(inset);
                assert!(f32::from(inside - sk.snap(px(inset))).abs() < 1e-5, "{inset} at {scale}");
            }
        }
        // Two logical pixels at 125% are exactly halfway between two and three.
        let sk = Skin::for_scale(1.25);
        for (logical, device) in [(2.0, 2.0), (-2.0, -2.0), (2.01, 3.0), (-2.01, -3.0)] {
            assert_eq!(sk.snap(raw(logical)), raw(device / 1.25));
        }
    }

    #[test]
    fn choices_share_a_row_evenly() {
        // two, three and four of them, on whole units
        for n in [2.0, 3.0, 4.0] {
            assert_eq!((FIELD - 4.0) % n, 0.0);
        }
        assert_eq!(columns(4, breadth("Bursts"), FIELD - 4.0), 4);
        assert_eq!(columns(3, breadth("Cautious"), FIELD - 4.0), 3);
        // too long for one line: two full ones, not three and a stray
        assert_eq!(columns(4, breadth("kestrel-large"), FULL - 4.0), 2);
        assert_eq!(columns(1, 0.0, FULL), 1);
        assert_eq!(columns(0, 0.0, FULL), 1);
    }
}
