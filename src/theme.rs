//! CLI startup report and progress colours. The GUI uses its own skin.

use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug, clap::ValueEnum, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Palette {
    /// Green phosphor -- the goblin house style.
    Phosphor,
    /// Amber P3 monitor.
    Amber,
    /// Black / cyan / magenta, the way a CGA card did it.
    Cga,
    /// White phosphor, no hue at all.
    Mono,
}

static ACTIVE: OnceLock<Palette> = OnceLock::new();

pub fn set(p: Palette) {
    let _ = ACTIVE.set(p);
}

/// Every colour a surface can ask for, as xterm-256 indices.
#[derive(Clone, Copy)]
pub struct Theme {
    /// The goblin mascot and wordmark.
    pub logo: u8,
    /// Selected / emphasised values -- the brightest thing on screen.
    pub accent: u8,
    /// Ordinary body text.
    pub text: u8,
    /// Secondary text: paths, counts, parentheticals.
    pub muted: u8,
    pub ok: u8,
    pub warn: u8,
    pub bad: u8,
    /// The filled and unfilled halves of a progress bar.
    pub bar: u8,
    pub bar_dim: u8,
}

/// The palette table. One row per palette, no computation -- a palette is a set
/// of decisions, and deriving one from another only makes both harder to tune.
pub fn theme() -> Theme {
    match ACTIVE.get().copied().unwrap_or(Palette::Phosphor) {
        Palette::Phosphor => Theme {
            logo: 118,
            accent: 231,
            text: 114,
            muted: 65,
            ok: 82,
            warn: 220,
            bad: 196,
            bar: 82,
            bar_dim: 238,
        },
        Palette::Amber => Theme {
            logo: 214,
            accent: 231,
            text: 214,
            muted: 130,
            ok: 214,
            warn: 227,
            bad: 203,
            bar: 214,
            bar_dim: 236,
        },
        Palette::Cga => Theme {
            logo: 51,
            accent: 231,
            text: 51,
            muted: 244,
            ok: 51,
            warn: 213,
            bad: 201,
            bar: 51,
            bar_dim: 236,
        },
        Palette::Mono => Theme {
            logo: 252,
            accent: 231,
            text: 250,
            muted: 244,
            ok: 252,
            warn: 231,
            bad: 210,
            bar: 252,
            bar_dim: 236,
        },
    }
}

/// The goblin mascot, four lines, with NO indent baked in: whoever prints it
/// applies its own and pads to `MASCOT_W`.
///
/// `mascot_is_centred` requires every row to sit on ONE axis. With the axis at
/// 6 that makes every row an odd number of visible columns (a row of width `L`
/// starts at `(7 - L) / 2`); an even-width row cannot land on it.
pub const MASCOT: [&str; 4] = [
    " /\\,/\\",
    "\\(o.o)/",
    " |___|",
    "  / \\",
];

/// The width every mascot line pads to, so whatever a surface prints beside the
/// art starts in ONE column rather than stepping in and out with the face.
pub const MASCOT_W: usize = 8;

/// One line of the mascot, indented and padded.
pub fn mascot_line(i: usize, indent: usize) -> String {
    format!("{:indent$}{:<MASCOT_W$}", "", MASCOT[i])
}

/// An xterm-256 index as a `console` colour (the processing console).
pub fn con(idx: u8) -> console::Color {
    console::Color::Color256(idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The mascot's lines must share ONE vertical axis: ears over the face, mouth
    // centred under it. (`first + last` rather than a midpoint, to keep the
    // comparison in integers.)
    #[test]
    fn mascot_is_centred() {
        let axis: Vec<usize> = MASCOT
            .iter()
            .map(|l| {
                let first = l.len() - l.trim_start().len();
                let last = l.trim_end().len() - 1;
                first + last
            })
            .collect();
        assert!(
            axis.windows(2).all(|w| w[0] == w[1]),
            "every mascot line shares one axis, got {axis:?}"
        );
        // and none may overrun the column the art is padded into
        for l in MASCOT {
            assert!(l.len() <= MASCOT_W, "{l:?} fits in {MASCOT_W} columns");
        }
    }

    // Whatever a surface prints beside the art has to start in one column, or
    // the header text steps in and out as the face widens and narrows.
    #[test]
    fn mascot_lines_pad_to_one_column() {
        let widths: Vec<usize> = (0..MASCOT.len()).map(|i| mascot_line(i, 2).len()).collect();
        assert!(widths.iter().all(|w| *w == 2 + MASCOT_W), "got {widths:?}");
    }
}
