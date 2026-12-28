//! Links in, local videos out: `yt-dlp` fetches a pasted URL and the rest of
//! the pipeline never learns it was not a file all along.
//!
//! yt-dlp is the USER'S OWN install, found on PATH. We do not ship it, fetch it,
//! or update it -- it moves faster than our release cycle and carries its own
//! extractor politics, and a tool the user installed is a tool the user can fix.
//!
//! A download lands in the directory the user is working in: the folder the
//! window shows, or the shell's working directory from a command line. The
//! script then lands beside it by the ordinary rule, which is the whole reason
//! this is not a cache: a funscript is useless without the video it was timed
//! against, so a download is a document the user keeps, not scratch we clean up.

use anyhow::{bail, Context, Result};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The filename yt-dlp will write. PINNED rather than inherited: the target path
/// is predicted before the download starts (so a link already fetched is not
/// fetched twice), and a default that shifted under us would break that
/// prediction silently. The `[id]` keeps two videos of the same name apart.
const OUT_TEMPLATE: &str = "%(title)s [%(id)s].%(ext)s";

/// Best video + best audio, remuxed (not re-encoded) into mp4, falling back to
/// the best single stream. One container for every source keeps the prediction
/// above exact, and mp4 is what every player opens.
const FORMAT: &[&str] = &["-f", "bv*+ba/b", "--merge-output-format", "mp4"];

/// Every yt-dlp launch starts here, because every one of them has to agree with
/// us about what its output means.
///
/// yt-dlp is Python, and Python encodes a piped stdout in the machine's own
/// codepage -- cp1252, cp932, cp936, whatever the user's Windows was installed
/// as -- with unmappable characters DROPPED rather than flagged. The path it
/// prints for a video titled outside that codepage would then come back as a
/// name no file has, and the prediction the whole feature rests on (fetch once,
/// find it again next run) would miss on exactly the titles a person is most
/// likely to paste. `PYTHONIOENCODING` is what sets that encoding, and it is
/// read by a frozen yt-dlp.exe as much as by a script; a Windows console
/// handle is written through the wide API either way, so the bar the user
/// watches during a blocking fetch is unaffected.
fn yt_dlp() -> Command {
    let mut c = crate::proc::command("yt-dlp");
    c.env("PYTHONIOENCODING", "utf-8");
    c
}

/// Is this argument a link rather than a path? Deliberately narrow: only the two
/// schemes a browser puts on the clipboard, so a local file whose name happens to
/// contain a colon is never mistaken for one.
pub fn is_url(s: &str) -> bool {
    let s = s.trim();
    s.starts_with("http://") || s.starts_with("https://")
}

/// How to get the tool, said the same way wherever we have to say it.
pub const INSTALL_HINT: &str = "yt-dlp is not on PATH -- the goblins fetch links with it, but do \
                                not install it for you. Get it with:\n  winget install --id \
                                yt-dlp.yt-dlp\nthen open a new terminal and try again";

/// yt-dlp is not on PATH. An error of its own, because the window keeps the link
/// for whoever goes and installs it.
#[derive(Debug)]
pub struct NoTool;

impl std::fmt::Display for NoTool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(INSTALL_HINT)
    }
}

impl std::error::Error for NoTool {}

/// The probe, run ONCE and remembered: `None` when yt-dlp is not on PATH, else
/// the version it named -- empty if it ran but printed nothing readable. It
/// starts a process and takes about a second, so never on the window's own
/// thread.
fn probe() -> Option<&'static str> {
    static FOUND: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| {
            let out = yt_dlp().arg("--version").output().ok()?;
            if !out.status.success() {
                return None;
            }
            // yt-dlp prints its version and nothing else: "2025.06.09" from a
            // release, "2025.06.09.232809" from a nightly.
            Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
        })
        .as_deref()
}

/// Is yt-dlp on PATH? The startup report says that links are off without it.
pub fn available() -> bool {
    probe().is_some()
}

/// yt-dlp's version, for the startup report. Purely informational: `None` on
/// anything unexpected, and no caller reads that as an answer about whether
/// links work -- that one is `available`'s to give.
pub fn version() -> Option<&'static str> {
    probe().filter(|v| !v.is_empty())
}

/// yt-dlp on PATH, or an error that says how to get it. For the one path where
/// the user named a link outright and silence would be wrong.
pub fn have_tool() -> Result<()> {
    if !available() {
        bail!(NoTool);
    }
    Ok(())
}

/// Where this link WOULD land, without fetching a byte. `--simulate` resolves
/// the title and id the same way the real run will, so an existing file here is
/// the same video and the caller can skip the download entirely.
///
/// `extra` is the user's own yt-dlp arguments, and they are passed HERE as well
/// as to the download itself -- a format or template choice has to reach both
/// calls or the prediction stops describing what the download will write.
pub fn target(url: &str, dir: &Path, extra: &[String]) -> Result<PathBuf> {
    landing(dir, asking(url, dir, extra).output().context("yt-dlp failed to run")?)
}

/// The question [`target`] asks.
fn asking(url: &str, dir: &Path, extra: &[String]) -> Command {
    let mut c = yt_dlp();
    c.args(["--simulate", "--no-playlist", "--print", "filename", "-o", OUT_TEMPLATE])
        .args(FORMAT)
        .arg("-P")
        .arg(dir)
        .args(extra)
        .arg(url);
    c
}

/// The answer to it, as a path in `dir`.
fn landing(dir: &Path, out: std::process::Output) -> Result<PathBuf> {
    if !out.status.success() {
        bail!(
            "yt-dlp could not read that link: {}",
            String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("no reason given")
        );
    }
    let name = String::from_utf8_lossy(&out.stdout);
    let name = name.trim();
    if name.is_empty() {
        bail!("yt-dlp named no file for that link");
    }
    // yt-dlp prints the path already joined to -P; take only the file name so
    // the caller's directory is the one that decides where this goes
    Ok(dir.join(Path::new(name).file_name().unwrap_or_else(|| name.as_ref())))
}

/// How far along a download is, as the progress line reports it.
#[derive(Clone, Default)]
pub struct Progress {
    pub pct: f64,
    /// As yt-dlp formats it -- passed through as a string because it is for a
    /// human to read, not for us to compute with.
    pub eta: String,
}

/// What a fetch has to say for itself, as it happens.
enum Msg {
    /// Where it is going, once yt-dlp has resolved the title (a round trip).
    Dest(PathBuf),
    Progress(Progress),
    Done(Result<PathBuf>),
}

/// A running download, as seen from a surface with its own event loop. Every
/// blocking part -- looking for the tool, making the folder, resolving the name,
/// spawning, reading progress -- happens on the worker thread, because the window
/// asks for this while it draws, and a UI that freezes for a network round trip
/// is a broken UI.
pub struct Job {
    /// Held so that a download the lab leaves running does not look dead.
    #[cfg(feature = "ui-lab")]
    _lab: Option<std::sync::mpsc::Sender<Msg>>,
    rx: std::sync::mpsc::Receiver<Msg>,
    reins: std::sync::Arc<Reins>,
    dest: Option<PathBuf>,
}

/// What a download is stopped by, from any thread and at any moment: while
/// yt-dlp looks the link up, between two lines of progress, and during a merge
/// that says nothing at all.
#[derive(Default)]
struct Reins {
    stop: std::sync::atomic::AtomicBool,
    /// What runs right now.
    on: std::sync::Mutex<Option<crate::proc::Family>>,
}

impl Reins {
    fn pull(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(f) = &*self.on.lock().unwrap() {
            f.kill();
        }
    }

    fn check(&self) -> Result<()> {
        if self.stop.load(std::sync::atomic::Ordering::SeqCst) {
            bail!(crate::cancel::Cancelled);
        }
        Ok(())
    }

    /// Run a tool to its end, handing on each line it writes. What it says went
    /// wrong is read alongside: a pipe that nobody empties fills up, and the
    /// tool would wait on it forever.
    fn run(&self, mut c: Command, mut line: impl FnMut(&str)) -> Result<std::process::Output> {
        self.check()?;
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let (mut child, family) = crate::proc::Family::spawn(c)?;
        *self.on.lock().unwrap() = Some(family);
        // it may have been stopped while nothing was there to stop
        if self.check().is_err() {
            self.pull();
        }
        let mut err = child.stderr.take().expect("piped");
        let err = std::thread::spawn(move || {
            let mut all = Vec::new();
            let _ = std::io::Read::read_to_end(&mut err, &mut all);
            all
        });
        let mut from = BufReader::new(child.stdout.take().expect("piped"));
        let (mut stdout, mut one) = (Vec::new(), Vec::new());
        while matches!(from.read_until(b'\n', &mut one), Ok(n) if n > 0) {
            line(&String::from_utf8_lossy(&one));
            stdout.append(&mut one);
        }
        let status = child.wait();
        // its number is free for another process from here on
        self.on.lock().unwrap().take();
        let stderr = err.join().unwrap_or_default();
        self.check()?;
        Ok(std::process::Output { status: status.context("yt-dlp vanished")?, stdout, stderr })
    }
}

/// Progress lines are asked for in this shape -- one per line (`--newline`), so
/// a reader can take them a line at a time instead of parsing carriage returns.
const PROGRESS_TEMPLATE: &str = "GS %(progress._percent_str)s|%(progress._eta_str)s";

/// Begin fetching `url` into `dir`, without blocking the caller. A link already
/// on disk finishes on the first pump rather than through a second code path.
pub fn start(url: &str, dir: &Path, extra: &[String]) -> Job {
    let (tx, rx) = std::sync::mpsc::channel();
    let reins = std::sync::Arc::new(Reins::default());
    let (url_s, dir_s, reins_w) = (url.to_string(), dir.to_path_buf(), std::sync::Arc::clone(&reins));
    let extra_w = extra.to_vec();
    std::thread::spawn(move || {
        let done = work(&url_s, &dir_s, &extra_w, &tx, &reins_w);
        let _ = tx.send(Msg::Done(done));
    });
    Job {
        #[cfg(feature = "ui-lab")]
        _lab: None,
        rx, reins, dest: None
    }
}

/// The worker: resolve the name, then run the download and relay its progress.
/// Split out so every early return lands in one `Msg::Done`.
fn work(
    url: &str,
    dir: &Path,
    extra: &[String],
    tx: &std::sync::mpsc::Sender<Msg>,
    reins: &Reins,
) -> Result<PathBuf> {
    have_tool()?;
    reins.check()?;
    std::fs::create_dir_all(dir)
        .with_context(|| format!("cannot write downloads to {}", dir.display()))?;
    let started = std::time::SystemTime::now();
    let dest = landing(dir, reins.run(asking(url, dir, extra), |_| ()).context("yt-dlp failed to run")?)?;
    let _ = tx.send(Msg::Dest(dest.clone()));
    // Fetched before and still here: yt-dlp would say so itself, but answering
    // from disk costs nothing and keeps a re-paste instant.
    if dest.exists() {
        return Ok(dest);
    }
    let mut c = yt_dlp();
    c.args(["--no-playlist", "--newline", "--progress", "--progress-template", PROGRESS_TEMPLATE])
        .args(["-o", OUT_TEMPLATE])
        .args(FORMAT)
        .arg("-P")
        .arg(dir)
        // last, so a user argument beats ours wherever yt-dlp takes the last word
        .args(extra)
        .arg(url);
    let out = reins
        .run(c, |line| {
            if let Some(p) = parse_progress(line) {
                let _ = tx.send(Msg::Progress(p));
            }
        })
        .context("yt-dlp failed to run")?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        match why.lines().rev().find(|l| !l.trim().is_empty()) {
            Some(last) => bail!("yt-dlp failed: {last}"),
            None => bail!("yt-dlp failed"),
        }
    }
    // A merge can land a different container than predicted; trust the disk.
    Ok(settled(&dest, started))
}

impl Job {
    #[cfg(feature = "ui-lab")]
    pub(crate) fn lab(dir: PathBuf) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let to = dir.join("sample-01.mp4");
        tx.send(Msg::Dest(to.clone())).unwrap();
        tx.send(Msg::Progress(Progress { pct: 42., eta: "00:07".into() })).unwrap();
        if crate::gui::lab::has("offline") {
            tx.send(Msg::Done(Err(anyhow::anyhow!("Synthetic offline source")))).unwrap();
        } else if crate::gui::lab::has("notool") {
            tx.send(Msg::Done(Err(NoTool.into()))).unwrap();
        } else if crate::gui::lab::has("downloaded") {
            tx.send(Msg::Done(Ok(to))).unwrap();
        }
        Job { rx, reins: Default::default(), dest: None, _lab: Some(tx) }
    }
    /// Where the video is going, once yt-dlp has said. `None` until then.
    pub fn dest(&self) -> Option<&Path> {
        self.dest.as_deref()
    }

    /// Take everything the worker has said since the last call. `None` while it
    /// is still going; `Some` once it is finished, one way or the other.
    ///
    /// Never blocks: the caller is a draw loop.
    pub fn pump(&mut self, on: &mut impl FnMut(Progress)) -> Option<Result<PathBuf>> {
        loop {
            match self.rx.try_recv() {
                Ok(Msg::Dest(p)) => self.dest = Some(p),
                Ok(Msg::Progress(p)) => on(p),
                Ok(Msg::Done(r)) => return Some(r),
                // the worker always sends Done before dropping the sender, so a
                // dead channel without one means the thread itself died
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Some(Err(anyhow::anyhow!("the fetch died without saying why")))
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            }
        }
    }

}

/// A download nobody watches any more is stopped. The part-file stays where it
/// is, and pasting the same link again resumes from it.
impl Drop for Job {
    fn drop(&mut self) {
        self.reins.pull();
    }
}

/// Fetch a link and wait for it, letting yt-dlp draw its own progress on the
/// terminal it was started from. For the command line, where the user is looking
/// at a console and yt-dlp's bar is the one they already know.
pub fn fetch_blocking(url: &str, dir: &Path, extra: &[String]) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("cannot write downloads to {}", dir.display()))?;
    let started = std::time::SystemTime::now();
    let dest = target(url, dir, extra)?;
    if dest.exists() {
        return Ok(dest);
    }
    let status = yt_dlp()
        .args(["--no-playlist", "-o", OUT_TEMPLATE])
        .args(FORMAT)
        .arg("-P")
        .arg(dir)
        .args(extra)
        .arg(url)
        .status()
        .context("yt-dlp failed to start")?;
    if !status.success() {
        bail!("yt-dlp could not fetch that link");
    }
    Ok(settled(&dest, started))
}

/// The predicted path if it exists, else the same stem under whatever extension
/// the merge actually produced (`.mkv` when a codec cannot live in mp4), else
/// the video this download is the only plausible author of.
///
/// That last step is the net under the prediction rather than a second way of
/// making it. The name comes back from yt-dlp as text, and text can arrive
/// spelled differently than it landed on disk -- a title normalized one way in
/// the print and the other in the filename, a character the tool's own output
/// encoding could not carry. A download that yt-dlp says succeeded HAS left a
/// file, so a newly written video in the directory it was told to write to is
/// that file, and answering with it beats handing the caller a path nothing is
/// at.
fn settled(dest: &Path, since: std::time::SystemTime) -> PathBuf {
    if dest.exists() {
        return dest.to_path_buf();
    }
    let (Some(dir), Some(stem)) = (dest.parent(), dest.file_stem()) else {
        return dest.to_path_buf();
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return dest.to_path_buf();
    };
    // Filesystem timestamps are coarser than a call to the clock, so the window
    // opens slightly before the download did rather than exactly at it.
    let window = since - std::time::Duration::from_secs(2);
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    for p in rd.flatten().map(|e| e.path()) {
        if p.extension() == Some("part".as_ref()) {
            continue;
        }
        if p.file_stem() == Some(stem) {
            return p;
        }
        if !crate::is_video(&p) {
            continue;
        }
        let Ok(t) = p.metadata().and_then(|m| m.modified()) else { continue };
        if t >= window && newest.as_ref().is_none_or(|(best, _)| t > *best) {
            newest = Some((t, p));
        }
    }
    newest.map(|(_, p)| p).unwrap_or_else(|| dest.to_path_buf())
}

/// `GS  42.3%|00:31` -> a `Progress`. Anything else is yt-dlp talking
/// about something other than progress, and is not our business.
fn parse_progress(line: &str) -> Option<Progress> {
    let rest = line.trim().strip_prefix("GS ")?;
    let mut f = rest.split('|');
    let pct = f.next()?.trim().trim_end_matches('%').parse::<f64>().ok()?;
    Some(Progress {
        pct,
        eta: f.next().unwrap_or("").trim().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_links_are_links() {
        assert!(is_url("https://example.com/watch?v=abc"));
        assert!(is_url("  http://example.com/x  "));
        assert!(!is_url(r"C:\videos\clip.mp4"));
        assert!(!is_url(r"D:\odd name; http.mp4"));
        assert!(!is_url("clip.mp4"));
        assert!(!is_url("ftp://example.com/x.mp4"));
    }

    /// A command line for the shell of this system.
    fn shell(windows: &str, unix: &str) -> Command {
        let (sh, flag, line) = if cfg!(windows) { ("cmd", "/c", windows) } else { ("sh", "-c", unix) };
        let mut c = Command::new(sh);
        c.args([flag, line]);
        c
    }

    /// What the tool started is stopped with it, although it says nothing and
    /// still holds the pipe that is read here.
    #[test]
    fn a_cancelled_download_stops_all_of_its_processes_at_once() {
        let reins = std::sync::Arc::new(Reins::default());
        let puller = reins.clone();
        let (began, started) = (std::time::Instant::now(), std::sync::mpsc::channel());
        let t = std::thread::spawn(move || {
            started.1.recv().unwrap();
            puller.pull();
        });
        let c = shell("echo up& ping -n 30 127.0.0.1 >&2", "echo up; sleep 30; echo late");
        let e = reins.run(c, |l| started.0.send(assert_eq!(l.trim(), "up")).unwrap()).unwrap_err();
        assert!(crate::cancel::is_cancel(&e), "{e:#}");
        assert!(began.elapsed() < std::time::Duration::from_secs(10), "it waited for a process that was left");
        t.join().unwrap();
        // and nothing more is started for it
        assert!(reins.run(shell("echo up", "echo up"), |_| panic!("it ran")).is_err());
    }

    /// The real yt-dlp, on a video that this test hands out slowly: letting go of
    /// the download hangs up on whoever serves it.
    #[test]
    #[ignore = "needs yt-dlp on PATH: cargo test -- --ignored the_real_tool"]
    fn the_real_tool_hangs_up_when_it_is_cancelled() {
        use std::io::{Read, Write};
        use std::time::{Duration, Instant};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/clip.mp4", server.local_addr().unwrap());
        let (hung_up, gone) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let hung_up = hung_up.clone();
                std::thread::spawn(move || {
                    let (mut s, mut asked) = (s, [0u8; 4096]);
                    let n = s.read(&mut asked).unwrap_or(0);
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 40000000\r\nConnection: close\r\n\r\n");
                    if asked[..n].starts_with(b"HEAD") {
                        return;
                    }
                    let mut sent = 0;
                    while sent < 40_000_000 && s.write_all(&[7u8; 40_000]).is_ok() {
                        sent += 40_000;
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    let _ = hung_up.send(sent);
                });
            }
        });
        let dir = std::env::temp_dir().join(format!("gs_dl_real_{}", std::process::id()));
        let mut job = start(&url, &dir, &[]);
        let (began, mut far) = (Instant::now(), 0.0);
        while far < 3.0 {
            assert!(began.elapsed() < Duration::from_secs(40), "nothing came");
            if let Some(r) = job.pump(&mut |p| far = p.pct) {
                panic!("it ended by itself: {r:?}");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // the look before the download hung up as well
        while gone.try_recv().is_ok() {}
        let t = Instant::now();
        drop(job);
        assert!(t.elapsed() < Duration::from_millis(100), "the window would have waited");
        let sent = gone.recv_timeout(Duration::from_secs(5)).expect("it went on downloading");
        assert!(sent < 40_000_000);
        std::thread::sleep(Duration::from_millis(300));
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert!(left.iter().any(|n| n.to_string_lossy().ends_with(".part")), "{left:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// More complaints than a pipe holds do not bring a download to a halt.
    #[test]
    fn a_tool_that_complains_a_lot_still_finishes() {
        let line = "x".repeat(200);
        let c = shell(
            &format!("(for /L %i in (1,1,1500) do @echo {line}) 1>&2 & echo done"),
            &format!("i=0; while [ $i -lt 1500 ]; do echo {line} >&2; i=$((i+1)); done; echo done"),
        );
        let mut said = String::new();
        let out = Reins::default().run(c, |l| said.push_str(l.trim())).unwrap();
        assert!(out.status.success() && said == "done");
        assert!(out.stderr.len() >= 300_000, "{}", out.stderr.len());
    }

    #[test]
    fn progress_lines_parse_and_others_are_ignored() {
        let p = parse_progress("GS  42.3%|00:31\n").expect("a progress line");
        assert!((p.pct - 42.3).abs() < 1e-9);
        assert_eq!(p.eta, "00:31");
        // yt-dlp's own chatter, and a half-written line, are not progress
        assert!(parse_progress("[youtube] Extracting URL: https://...").is_none());
        assert!(parse_progress("GS NA|NA").is_none());
        assert!(parse_progress("").is_none());
    }

    #[test]
    fn a_finished_download_is_found_under_any_extension() {
        let dir = std::env::temp_dir().join(format!("gs_dl_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let started = std::time::SystemTime::now();
        let predicted = dir.join("Clip [abc123].mp4");
        // the merge produced .mkv instead, and left a part-file behind
        std::fs::write(dir.join("Clip [abc123].mkv"), b"x").unwrap();
        std::fs::write(dir.join("Clip [abc123].mp4.part"), b"x").unwrap();
        assert_eq!(settled(&predicted, started), dir.join("Clip [abc123].mkv"));
        // and when the prediction was right, it wins outright
        std::fs::write(&predicted, b"x").unwrap();
        assert_eq!(settled(&predicted, started), predicted);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The name yt-dlp printed and the name it wrote can differ by more than an
    /// extension -- a title spelled one way in the print and another on disk is
    /// a mismatch no stem search closes. The download still happened, so the
    /// video written while it ran is the answer, and a file that was already
    /// sitting in the folder is not.
    #[test]
    fn a_download_that_landed_under_another_name_is_still_found() {
        let dir = std::env::temp_dir().join(format!("gs_dl_name_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("something else.mp4");
        std::fs::write(&old, b"x").unwrap();
        // the clock the fetch started on, a beat after the file that predates it
        let started = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        let landed = dir.join("Cafe [abc123].mp4");
        std::fs::write(&landed, b"x").unwrap();
        filetime_now(&landed, started);
        let predicted = dir.join("Caf\u{fffd} [abc123].mp4");
        assert_eq!(settled(&predicted, started), landed);
        // nothing new in the folder: the prediction comes back unchanged rather
        // than an unrelated file the user already had
        let _ = std::fs::remove_file(&landed);
        assert_eq!(settled(&predicted, started), predicted);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Give a file a modification time, so the window `settled` reads can be
    /// tested without waiting on a clock.
    fn filetime_now(p: &Path, t: std::time::SystemTime) {
        let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(t).unwrap();
    }
}
