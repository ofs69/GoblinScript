//! One folder, as the window shows it: what is in it, which videos have a
//! script, and how long they run.
//!
//! Nothing here runs on the window's own thread: a drive may be slow, asleep
//! or gone, and a network that is gone takes 20 s to say so. The listing is one
//! `read_dir` and nothing else. Whatever costs a process or a file per video is
//! asked for the rows on screen first and answered by threads of its own.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::{is_video, script_kind, ScriptKind};

/// What one probe told us about a listed video: how long it runs, and whether
/// the VR detector reads it as VR.
#[derive(Clone, Copy)]
pub struct Probed {
    /// `None` = ffprobe could not read it, which is not the same as pending.
    pub dur_ms: Option<f64>,
    pub vr: bool,
}

/// Every probe this session, keyed by path. Workers insert, the draw reads; a
/// path that is absent is still in flight and draws as `--:--`.
pub type Probes = Arc<Mutex<HashMap<PathBuf, Probed>>>;

/// The rows the probe pool should look at next -- rewritten by the draw to
/// whatever is on screen, so the work follows the cursor.
pub type Want = Arc<Mutex<Vec<PathBuf>>>;

/// Probes run on this many threads. ffprobe is a process LAUNCH per video, which
/// is why the pool is fed the visible rows and not the directory: a folder of
/// thousands would otherwise spend minutes spawning processes for rows nobody
/// will scroll to, in competition with the app for the same disk.
const PROBE_WORKERS: usize = 4;

/// Rows either side of the screen the probe pool reads ahead by, so a slow
/// scroll finds its durations already home instead of watching them arrive.
pub const PROBE_LOOKAHEAD: usize = 40;

/// The drive letters that exist, from the bitmask the OS already holds. NOT a
/// `Path::exists()` per letter: that TOUCHES each drive, so an empty optical
/// bay spins up and a disconnected network mapping waits out its timeout --
/// seconds of freeze, on the one screen the window opens to.
#[cfg(windows)]
fn drives() -> Vec<PathBuf> {
    let mask = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
    (0..26u32)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| PathBuf::from(format!("{}:\\", (b'A' + i as u8) as char)))
        .collect()
}

/// Everywhere else there is one root, and it is always there.
#[cfg(not(windows))]
fn drives() -> Vec<PathBuf> {
    vec![PathBuf::from("/")]
}

/// One row of the folder being browsed, as the single `read_dir` pass left it.
/// Nothing here costs a syscall of its own: the name set that pass collected
/// answers "is there a script beside it" for every video at once.
pub struct Row {
    pub path: PathBuf,
    /// The lowercased file name the filter matches against, folded ONCE when
    /// the folder is listed. The filter runs on every keystroke over every row,
    /// so folding there instead would be an allocation per row per keypress.
    pub key: String,
    /// A `.funscript` sits beside this video. Meaningless on a directory row.
    pub scripted: bool,
}

/// The subfolders and the videos of one folder.
pub type Listed = (Vec<Row>, Vec<Row>);

/// One folder read from disk, subfolders and videos, each by name. `None` is
/// the drive list, above every root.
///
/// ONE pass over the directory: the names it collects on the way past are
/// already the answer to "does this video have a script beside it", so that
/// question costs a set lookup rather than a `stat` per video.
pub fn list_folder(cur: Option<&Path>) -> std::io::Result<Listed> {
    let key = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let row = |path: PathBuf, key: String| Row { path, key, scripted: false };
    let Some(dir) = cur else {
        let drives = drives().into_iter().map(|d| {
            let k = d.display().to_string().to_lowercase();
            row(d, k)
        });
        return Ok((drives.collect(), Vec::new()));
    };
    let (mut folders, mut videos) = (Vec::new(), Vec::new());
    // the bare stems of every `.funscript` seen on the way past
    let mut scripts: std::collections::HashSet<String> = std::collections::HashSet::new();
    for e in std::fs::read_dir(dir)?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.starts_with('$') || name == "System Volume Information" {
            continue;
        }
        let path = e.path();
        // `file_type()` here is free: it comes out of the directory entry the
        // walk already read.
        match e.file_type() {
            Ok(t) if t.is_dir() => {
                let k = key(&path);
                folders.push(row(path, k));
            }
            Ok(t) if t.is_file() => {
                if is_video(&path) {
                    let k = key(&path);
                    videos.push(row(path, k));
                } else if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("funscript"))
                {
                    let stem = path.file_stem().unwrap_or_default();
                    scripts.insert(stem.to_string_lossy().to_lowercase());
                }
            }
            _ => {}
        }
    }
    for v in &mut videos {
        let stem = v.path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        v.scripted = scripts.contains(&stem);
    }
    folders.sort_by(|a, b| a.key.cmp(&b.key));
    videos.sort_by(|a, b| a.key.cmp(&b.key));
    Ok((folders, videos))
}

/// The videos among some paths, and whether each has a script. A folder stands
/// for the videos in it.
pub fn gather(paths: &[PathBuf]) -> Vec<(PathBuf, bool)> {
    let mut found = Vec::new();
    for p in paths {
        if p.is_dir() {
            let videos = list_folder(Some(p)).map(|l| l.1).unwrap_or_default();
            found.extend(videos.into_iter().map(|r| (r.path, r.scripted)));
        } else if is_video(p) {
            found.push((p.clone(), p.with_extension("funscript").exists()));
        }
    }
    found
}

/// Whose scripts they are, by the path of the video.
pub type Kinds = Arc<Mutex<HashMap<PathBuf, ScriptKind>>>;

/// Reads whose scripts they are, which takes a look into each: what is in
/// `seen` first, the rows on screen, and then everything in `left`. One thread
/// for all of it, however often a folder is read again.
pub fn spawn_kinds(seen: &Want, left: &Want, kinds: &Kinds, stop: &Arc<AtomicBool>) {
    let (seen, left, kinds, stop) = (Arc::clone(seen), Arc::clone(left), Arc::clone(kinds), Arc::clone(stop));
    std::thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            let first = seen.lock().unwrap().pop();
            if first.as_ref().is_some_and(|p| kinds.lock().unwrap().contains_key(p)) {
                continue;
            }
            let Some(p) = first.or_else(|| left.lock().unwrap().pop()) else {
                std::thread::sleep(Duration::from_millis(40));
                continue;
            };
            let k = script_kind(&p.with_extension("funscript"));
            kinds.lock().unwrap().insert(p, k);
        }
    });
}

/// The probe pool: spawned once, alive until `stop`, reading whatever `want`
/// currently holds. One ffprobe per video, for the duration column and the VR
/// guess.
///
/// It reads a WANT-LIST rather than draining the folder, because a probe is a
/// process launch: a folder of thousands would spend minutes spawning them for
/// rows nobody scrolls to, competing with the app for the same disk, and the
/// duration column only ever shows the rows on screen. The draw rewrites the
/// list, so the work follows the cursor. A path is probed once per session, and
/// a failed probe is recorded as failed rather than retried on every
/// re-listing.
pub fn spawn_probes(want: &Want, probes: &Probes, stop: &Arc<AtomicBool>) {
    for _ in 0..PROBE_WORKERS {
        let want = Arc::clone(want);
        let probes = Arc::clone(probes);
        let stop = Arc::clone(stop);
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let next = want.lock().unwrap().pop();
                let Some(p) = next else {
                    // Nothing on screen needs a probe. Idle cheaply rather than
                    // spinning: the draw refills the list at its own rate and
                    // there is nothing to race for.
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                };
                if probes.lock().unwrap().contains_key(&p) {
                    continue;
                }
                let got = crate::vr::probe_summary(&p);
                let probed = Probed {
                    dur_ms: got.map(|(d, _)| d).filter(|d| *d > 0.0),
                    vr: got.is_some_and(|(_, vr)| vr),
                };
                probes.lock().unwrap().insert(p, probed);
            }
        });
    }
}

/// Open a folder, with one entry in it selected where there is one. Best
/// effort: the window stays up either way, and a failed spawn is not worth
/// an error line over.
#[cfg(not(feature = "ui-lab"))]
pub fn reveal(dir: &Path, here: Option<&Path>) {
    #[cfg(windows)]
    let r = {
        use std::os::windows::process::CommandExt;
        // explorer.exe parses its own command line, and `/select,` plus the
        // path is ONE token whose path carries its own quotes. The normal
        // argument escaping quotes the WHOLE token as soon as the path holds
        // a space ("/select,D:\My Videos\a.mp4"), which explorer answers by
        // opening the default folder instead -- so build the line by hand.
        let raw = match here {
            Some(p) => {
                let mut s = std::ffi::OsString::from("/select,\"");
                s.push(explorer_path(p));
                s.push("\"");
                s
            }
            None => {
                let mut s = std::ffi::OsString::from("\"");
                s.push(explorer_path(dir));
                s.push("\"");
                s
            }
        };
        std::process::Command::new("explorer.exe").raw_arg(raw).spawn()
    };
    #[cfg(not(windows))]
    let r = {
        let _ = here; // no portable "open the folder AND select this" verb
        std::process::Command::new("xdg-open").arg(dir).spawn()
    };
    let _ = r;
}

#[cfg(feature = "ui-lab")]
pub fn reveal(_: &Path, _: Option<&Path>) {
    super::lab::stub("reveal");
}

/// A path explorer.exe will actually accept: absolute, because it resolves a
/// relative one against the ALREADY-RUNNING shell's directory rather than
/// ours, and backslash-separated, because a forward slash ends the path as
/// far as it is concerned (a remembered `last_dir` can be either). Not
/// `canonicalize()`: that yields a `\\?\` prefix explorer cannot parse at
/// all. Wide throughout, so a name that is not valid UTF-8 survives.
#[cfg(windows)]
fn explorer_path(p: &Path) -> std::ffi::OsString {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| p.to_path_buf(), |c| c.join(p))
    };
    let wide: Vec<u16> = abs
        .as_os_str()
        .encode_wide()
        .map(|c| if c == b'/' as u16 { b'\\' as u16 } else { c })
        .collect();
    std::ffi::OsString::from_wide(&wide)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One level, folders and videos apart and by name, and each video knows
    /// whether a script lies beside it -- whatever the case of either name.
    #[test]
    fn a_folder_lists_its_own_videos_and_their_scripts() {
        let root = std::env::temp_dir().join(format!("goblin_folder_list_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("deeper")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        for name in ["b.mkv", "A.mp4", "sleeve.jpg", "a.FUNSCRIPT", "alone.funscript", "deeper/c.mp4"] {
            std::fs::write(root.join(name), b"").unwrap();
        }
        let (folders, videos) = list_folder(Some(&root)).unwrap();
        let keys = |rows: &[Row]| rows.iter().map(|r| (r.key.clone(), r.scripted)).collect::<Vec<_>>();
        assert_eq!(keys(&folders), [("deeper".to_string(), false)]);
        assert_eq!(keys(&videos), [("a.mp4".to_string(), true), ("b.mkv".to_string(), false)]);
        assert!(!list_folder(None).unwrap().0.is_empty(), "above every root there is at least one drive");
        assert!(list_folder(Some(&root.join("gone"))).is_err(), "a folder that is not there is not an empty one");
        // brought in: a folder is the videos in it, and only videos count
        let brought = gather(&[root.join("deeper"), root.join("sleeve.jpg"), root.join("b.mkv"), root.join("gone")]);
        assert_eq!(brought, [(root.join("deeper").join("c.mp4"), false), (root.join("b.mkv"), false)]);
        assert!(gather(std::slice::from_ref(&root)).iter().any(|v| v.1));
        let _ = std::fs::remove_dir_all(&root);
    }

    // explorer.exe is unforgiving about all three of these, and answers a path
    // it dislikes by opening the default folder rather than failing -- so the
    // wrongness is silent, and only a test sees it.
    #[cfg(windows)]
    #[test]
    fn explorer_paths_are_absolute_and_backslashed() {
        let p = explorer_path(Path::new(r"D:/My Videos/a.mp4"));
        assert_eq!(p.to_string_lossy(), r"D:\My Videos\a.mp4");
        let cwd = std::env::current_dir().unwrap();
        let rel = explorer_path(Path::new("sub/clip.mp4"));
        assert_eq!(rel.to_string_lossy(), cwd.join(r"sub\clip.mp4").to_string_lossy());
        // a `\\?\` prefix is what canonicalize() would add, and explorer cannot
        // parse it -- this path must reach it exactly as given
        assert_eq!(explorer_path(Path::new(r"C:\vids")).to_string_lossy(), r"C:\vids");
    }
}
