//! The startup report, dressed as a BIOS power-on self-test.
//!
//! Every line is a REAL check -- ffmpeg's version, the host's memory and core
//! count, the resumable drafts sitting in the cache, the bundle's checkpoint and
//! the provider chain this build will try. The only invention is the framing (and
//! the goblin headcount, which is the thread count wearing a hat). That is the
//! rule the whole screen lives by: a fake BIOS is fine, a fake diagnostic is not,
//! because this is also the first thing a user pastes into a bug report.
//!
//! Every line lands at once: whoever named videos on a command line is driving a
//! tool, and the report is its header.

use crate::theme::{con, theme};
use console::style;

/// The right-hand verdict on a POST line.
#[derive(Clone, Copy)]
pub enum Status {
    Ok,
    Ready,
    /// The check passed but the number is below what the goblins want. Never a
    /// refusal -- the app runs anyway, and this is the line the user quotes when
    /// they ask why it is slow.
    Warn,
}

impl Status {
    fn text(self) -> &'static str {
        match self {
            Status::Ok => "[ OK ]",
            Status::Ready => "[READY]",
            Status::Warn => "[WARN]",
        }
    }

    fn color(self, t: &crate::theme::Theme) -> u8 {
        match self {
            Status::Ok | Status::Ready => t.ok,
            Status::Warn => t.warn,
        }
    }
}

/// Where the label's dot leader ends. Wide enough for the longest label, so the
/// values line up in a column instead of stair-stepping.
const LEADER: usize = 34;
/// How wide the value field is before the status chip.
const VALUE: usize = 26;

/// Keep a value inside its column so the status chips stay in one line down the
/// right edge. An over-long value is cut with a trailing `~` rather than being
/// allowed to shove the chip out of alignment.
fn fit(v: &str) -> String {
    if v.chars().count() <= VALUE {
        return v.to_string();
    }
    let mut s: String = v.chars().take(VALUE - 1).collect();
    s.push('~');
    s
}

pub struct Post;

impl Post {
    /// Open the report and print the banner.
    pub fn begin() -> Post {
        Post.banner();
        Post
    }

    /// The mascot and the copyright block.
    fn banner(&self) {
        let t = theme();
        // The art is padded to one column by `mascot_line`, so the text beside
        // it starts in the same place on every row instead of stepping in and
        // out as the face widens and narrows.
        let art = |i: usize| style(crate::theme::mascot_line(i, 2)).fg(con(t.logo)).bold();
        let head = |s: &str| style(s.to_string()).fg(con(t.accent)).bold();
        let sub = |s: &str| style(s.to_string()).fg(con(t.muted));
        println!();
        println!(
            "{}    {}",
            art(0),
            head(&format!(
                "GOBLIN INDUSTRIES (R) SCRIPT BIOS v{}",
                env!("CARGO_PKG_VERSION")
            ))
        );
        println!("{}    {}", art(1), sub("Copyright (C) 1987-2026, Goblin Industries Ltd."));
        println!("{}    {}", art(2), sub("All goblins reserved."));
        println!("{}", art(3));
        println!("  {}", style("-".repeat(66)).fg(con(t.muted)));
    }

    /// One POST line: `label .......... value        [ OK ]`.
    pub fn line(&self, label: &str, value: &str, status: Status) {
        let t = theme();
        let dots = LEADER.saturating_sub(label.chars().count());
        println!(
            "  {} {} {} {}",
            style(label.to_string()).fg(con(t.text)),
            style(".".repeat(dots)).fg(con(t.muted)),
            style(format!("{:<VALUE$}", fit(value))).fg(con(t.accent)),
            style(status.text().to_string()).fg(con(status.color(&t))).bold(),
        );
    }

    /// An unindented aside under a line -- used for the things a user needs to
    /// act on (a missing tool, resumable work) rather than merely observe.
    pub fn note(&self, text: &str) {
        let t = theme();
        println!("       {}", style(text.to_string()).fg(con(t.muted)));
    }

    /// The memory line.
    pub fn memory(&self, total_kb: u64, status: Status) {
        let t = theme();
        let label = "Memory test";
        let dots = LEADER.saturating_sub(label.chars().count());
        let head = format!(
            "  {} {} ",
            style(label.to_string()).fg(con(t.text)),
            style(".".repeat(dots)).fg(con(t.muted)),
        );
        println!(
            "{head}{} {}",
            style(format!("{:<VALUE$}", format!("{total_kb} KB"))).fg(con(t.accent)),
            style(status.text().to_string()).fg(con(status.color(&t))).bold(),
        );
    }

    /// Close the report.
    pub fn end(&self) {
        let t = theme();
        println!("  {}", style("-".repeat(66)).fg(con(t.muted)));
    }
}

#[cfg(windows)]
fn total_memory_bytes() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut memory = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the buffer is writable and dwLength describes the entire struct.
    unsafe { GlobalMemoryStatusEx(&mut memory) }.ok()?;
    Some(memory.ullTotalPhys)
}

#[cfg(target_os = "linux")]
fn total_memory_bytes() -> Option<u64> {
    let memory = rustix::system::sysinfo();
    (memory.totalram as u64).checked_mul(u64::from(memory.mem_unit))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn total_memory_bytes() -> Option<u64> {
    None
}

/// The host half of the report: everything knowable without the model bundle.
pub fn system(p: &Post, cache_root: &std::path::Path, ffmpeg_version: Option<&str>) {
    match ffmpeg_version {
        Some(v) => p.line("Media subsystem (ffmpeg)", v, Status::Ok),
        // have_tools() has already run and passed, so a version we cannot parse
        // is a distributor quirk, not a missing tool
        None => p.line("Media subsystem (ffmpeg)", "present", Status::Ok),
    }

    // Links are an OPTIONAL trick, and the tool is the user's own.
    if crate::dl::available() {
        // a version we cannot read is a packaging quirk, not a missing tool
        p.line("Link fetcher (yt-dlp)", crate::dl::version().unwrap_or("on PATH"), Status::Ok);
    } else {
        p.line("Link fetcher (yt-dlp)", "not installed", Status::Warn);
        p.note("no yt-dlp on PATH -- links are off; local files are unaffected");
    }

    let crew = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    p.line("Goblin crew", &format!("{crew} on duty"), Status::Ok);

    // 8 GB is the floor the goblins are documented to want. Below it the app
    // still runs -- this is the line that explains why it struggled, not a gate.
    if let Some(total) = total_memory_bytes() {
        let status = if total < 8 * 1024 * 1024 * 1024 { Status::Warn } else { Status::Ok };
        p.memory(total / 1024, status);
        if matches!(status, Status::Warn) {
            p.note("under 8 GB of system memory -- long videos may struggle");
        }
    } else {
        p.line("Memory test", "unavailable", Status::Warn);
    }

    // Resumable work is the one line here a user may need to act on: a cache
    // directory left behind means a draft was interrupted and will pick up
    // where it stopped rather than paying for the encoder again.
    let resumable = std::fs::read_dir(cache_root)
        .map(|rd| rd.flatten().filter(|e| e.path().is_dir()).count())
        .unwrap_or(0);
    if resumable > 0 {
        p.line("Scratch store", &format!("{resumable} draft(s) held"), Status::Ok);
        p.note("interrupted drafts found -- re-running those videos resumes them");
    } else {
        p.line("Scratch store", "clear", Status::Ok);
    }
}

/// The device half: what the model is and which backends this build will try,
/// in the order it will try them. Printed once the bundle has loaded.
pub fn devices(p: &Post, man: &crate::bundle::Manifest) {
    p.line(
        "Neural core",
        &format!("{} @ {}px", man.encoder, man.enc_res),
        Status::Ok,
    );
    p.line(
        "Perception grid",
        &format!("{}x{} @ {} Hz", man.grid, man.grid, man.grid_fps),
        Status::Ok,
    );
    // the RUN name, not the checkpoint path: "runs/v21b_c253_rev_s888/
    // jepa_best.pt" is three times the column and only one part of it varies
    let run = std::path::Path::new(&man.checkpoint)
        .parent()
        .and_then(|d| d.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| man.checkpoint.clone());
    p.line("Weight bank", &run, Status::Ok);

    // The chain the session builder will actually walk (bundle::session), not a
    // claim about this machine -- which backend wins is only known once a
    // session is built, and that prints itself when it happens. `--cpu` takes
    // the GPU out of that chain, and gets the WARN chip: the run still works,
    // it is just the ~74x slower one, and this is the line that explains it.
    // A bundle whose attention cannot run on the CPU at all never reaches here
    // -- `main` refuses that combination before the report starts.
    if crate::bundle::force_cpu() {
        p.line("Accelerator chain", "CPU (forced by --cpu)", Status::Warn);
        p.note("the GPU is skipped -- expect hours where a graphics card takes minutes");
    } else {
        // A build has one GPU provider and no fallback to another: the CUDA
        // packages link Microsoft's runtime, which carries no DirectML EP at
        // all, so there is no second backend under either of them to name.
        let chain = if cfg!(any(feature = "cuda", not(windows))) {
            "CUDA -> CPU"
        } else {
            "DirectML -> CPU"
        };
        p.line("Accelerator chain", chain, Status::Ok);
    }
}

/// The sign-off.
pub fn ready(p: &Post) {
    p.line("Goblin runtime", "loaded", Status::Ready);
    p.end();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn startup_reports_physical_memory_in_bytes() {
        let total = total_memory_bytes().expect("physical memory");
        assert!(total >= 1024 * 1024 && total.is_multiple_of(1024));
        #[cfg(target_os = "linux")]
        if let Ok(info) = std::fs::read_to_string("/proc/meminfo") {
            let line = info.lines().find(|line| line.starts_with("MemTotal:")).unwrap();
            let kib: u64 = line.split_whitespace().nth(1).unwrap().parse().unwrap();
            assert_eq!(total, kib * 1024);
        }
    }

    // A value that outgrows its column must be cut, not allowed to shove the
    // status chip out of the right-hand line -- the alignment IS the read.
    #[test]
    fn long_values_are_cut_to_the_column() {
        assert_eq!(fit("v21b_c253_rev_s888"), "v21b_c253_rev_s888");
        let long = "runs/some_extremely_long_run_name/jepa_best.pt";
        let cut = fit(long);
        assert_eq!(cut.chars().count(), VALUE);
        assert!(cut.ends_with('~'), "a cut value is marked as cut: {cut}");
    }
}
