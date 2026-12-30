//! The working files: whose they are, what they take, and which of them may go.
//!
//! Every video has a folder of its own in the cache root, named by its
//! fingerprint (`cache::fingerprint`), and one more for every view a VR video
//! was aimed at. The name is what ties a folder to a video: it holds for one
//! that was stopped, has failed or was aimed anew, and it says which folders
//! nothing in the queue belongs to. What else lies in the root -- the queue, the
//! aims -- is not a working file and is never counted or deleted here.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// A folder that changed this recently may be in the hands of another
/// GoblinScript, on the command line or as a server: it is left alone.
const FRESH: Duration = Duration::from_secs(60 * 60);

/// One folder of working files.
#[derive(Debug, Clone)]
pub struct Lot {
    pub dir: PathBuf,
    /// The fingerprint of the video it was made from.
    pub print: String,
    /// What that video is called, where the folder says so.
    pub name: Option<String>,
    pub bytes: u64,
    /// The whole video was read; without that a draft was interrupted.
    whole: bool,
    changed: SystemTime,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Of a video in the queue.
    Queue,
    /// Interrupted, and not in the queue.
    Broken,
    /// Finished, and not in the queue any more.
    Done,
    /// Not in the queue, and changed too recently to be sure of.
    Recent,
}

/// The videos in the queue, and those taken off it since the app was started:
/// nobody else is at work on them.
#[derive(Default)]
pub struct Whose {
    pub queued: HashSet<String>,
    pub ours: HashSet<String>,
}

impl Whose {
    pub fn kind(&self, l: &Lot, now: SystemTime) -> Kind {
        let fresh = now.duration_since(l.changed).map_or(true, |age| age < FRESH);
        if self.queued.contains(&l.print) {
            Kind::Queue
        } else if fresh && !self.ours.contains(&l.print) {
            Kind::Recent
        } else if l.whole {
            Kind::Done
        } else {
            Kind::Broken
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Pile {
    pub videos: usize,
    pub bytes: u64,
}

/// One video, all of its views together.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub kind: Kind,
    pub print: String,
    pub name: Option<String>,
    pub bytes: u64,
    changed: SystemTime,
}

impl Item {
    /// How many days ago its files were written.
    pub fn days(&self) -> u64 {
        self.changed.elapsed().map_or(0, |t| t.as_secs() / (24 * 60 * 60))
    }
}

/// What there is of them, as of the last time somebody counted.
#[derive(Clone, Default, PartialEq)]
pub struct Census {
    /// The largest first.
    pub items: Vec<Item>,
    /// What is left on the disk they are on.
    pub free: Option<u64>,
    /// What each folder takes, by its name: one view of a video is no use to
    /// another.
    dirs: HashMap<String, u64>,
}

impl Census {
    pub fn take(lots: Vec<Lot>, whose: &Whose, free: Option<u64>, now: SystemTime) -> Census {
        let mut items: Vec<Item> = Vec::new();
        let dirs = lots
            .iter()
            .filter_map(|l| Some((l.dir.file_name()?.to_str()?.to_string(), l.bytes)))
            .collect();
        // the small print of a video whose space was freed is not worth a line
        for l in lots.into_iter().filter(|l| l.bytes > 0) {
            let kind = whose.kind(&l, now);
            match items.iter_mut().find(|i| i.kind == kind && i.print == l.print) {
                Some(i) => {
                    i.bytes += l.bytes;
                    i.changed = i.changed.max(l.changed);
                    i.name = i.name.take().or(l.name);
                }
                None => items.push(Item { kind, print: l.print, name: l.name, bytes: l.bytes, changed: l.changed }),
            }
        }
        items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.print.cmp(&b.print)));
        Census { items, free, dirs }
    }

    pub fn pile(&self, kind: Kind) -> Pile {
        let of = self.items.iter().filter(|i| i.kind == kind);
        Pile { videos: of.clone().count(), bytes: of.map(|i| i.bytes).sum() }
    }

    pub fn total(&self) -> u64 {
        self.items.iter().map(|i| i.bytes).sum()
    }

    /// What one folder takes.
    pub fn folder(&self, name: &str) -> u64 {
        self.dirs.get(name).copied().unwrap_or(0)
    }

    /// What one video takes, all of its views together.
    pub fn of(&self, print: &str) -> u64 {
        self.items.iter().filter(|i| i.print == print).map(|i| i.bytes).sum()
    }
}

#[cfg(feature = "ui-lab")]
pub(super) fn lab_census(root: &Path, short: bool) -> Census {
    let now = SystemTime::now();
    let lots = (1..=if super::lab::has("lots") { 16 } else { 4 })
        .filter(|i| root.join(format!("{i:016x}/data.bin")).exists()).map(|i| Lot {
        dir: root.join(format!("{i:016x}")),
        print: format!("{i:016x}"),
        name: Some(format!("Batch {i}")),
        bytes: i * 450_000_000,
        whole: i == 2,
        changed: now - Duration::from_secs(if i == 4 { 30 } else { 183_600 }),
    }).collect();
    let mut whose = Whose::default();
    whose.queued.insert(format!("{:016x}", 1));
    Census::take(lots, &whose, Some(if short { 1 } else { 40_000_000_000 }), now)
}

/// The fingerprint a folder is named by: `None` for whatever is not one of ours.
pub fn print_in(name: &str) -> Option<&str> {
    let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let (print, view) = name.split_once('-').map_or((name, None), |(p, v)| (p, Some(v)));
    (hex(print, 16) && view.is_none_or(|v| hex(v, 12))).then_some(print)
}

/// Whether it can be made again only at the price of reading the video. The
/// rest -- the cuts, and a crop somebody may have drawn by hand -- is small.
fn heavy(p: &Path) -> bool {
    p.extension().is_none_or(|e| e != "json")
}

pub fn lots(root: &Path) -> Vec<Lot> {
    let Ok(rd) = std::fs::read_dir(root) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(print) = print_in(&name) else { continue };
        // what is linked to from here is not ours, so it is asked about itself
        let Ok(m) = e.metadata() else { continue };
        if !m.is_dir() {
            continue;
        }
        let dir = e.path();
        let mut lot = Lot {
            print: print.to_string(),
            bytes: 0,
            name: crate::cache::name_of(&dir),
            whole: dir.join("meta.json").exists(),
            changed: SystemTime::UNIX_EPOCH,
            dir,
        };
        for f in std::fs::read_dir(&lot.dir).into_iter().flatten().flatten() {
            // asked of the file: the folder's own list lags behind one that is
            // being written
            let Ok(m) = std::fs::symlink_metadata(f.path()) else { continue };
            if m.is_file() && heavy(&f.path()) {
                lot.bytes += m.len();
                lot.changed = lot.changed.max(m.modified().unwrap_or(SystemTime::UNIX_EPOCH));
            }
        }
        if lot.changed == SystemTime::UNIX_EPOCH {
            lot.changed = m.modified().unwrap_or(lot.changed);
        }
        out.push(lot);
    }
    out
}

/// What has to go for the files outside the queue to take no more than `limit`:
/// the oldest first.
pub fn over(lots: Vec<Lot>, whose: &Whose, limit: u64, now: SystemTime) -> Vec<Lot> {
    let mut lots: Vec<(Kind, Lot)> = lots.into_iter().map(|l| (whose.kind(&l, now), l)).filter(|l| l.0 != Kind::Queue).collect();
    let mut total: u64 = lots.iter().map(|l| l.1.bytes).sum();
    lots.sort_by_key(|l| l.1.changed);
    let mut go = Vec::new();
    for (kind, l) in lots {
        if total <= limit {
            break;
        }
        if kind != Kind::Recent && l.bytes > 0 {
            total -= l.bytes;
            go.push(l);
        }
    }
    go
}

/// Delete what is large in a folder and keep what is small. `false` when some of
/// it is still there.
pub fn strip(dir: &Path) -> bool {
    let mut all = true;
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if heavy(&f.path()) {
            all &= std::fs::remove_file(f.path()).is_ok();
        }
    }
    // it vouches for files that are not there any more
    let _ = std::fs::remove_file(dir.join("meta.json"));
    all
}

/// How much is left on the disk a folder is on, or will be on once it is made.
pub fn free_space(dir: &Path) -> Option<u64> {
    let dir = std::path::absolute(dir).ok()?;
    let there = dir.ancestors().find(|d| d.is_dir())?;
    left_on(there)
}

#[cfg(windows)]
fn left_on(dir: &Path) -> Option<u64> {
    use windows::{core::HSTRING, Win32::Storage::FileSystem::GetDiskFreeSpaceExW};
    let mut free = 0u64;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(dir), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

#[cfg(not(windows))]
fn left_on(dir: &Path) -> Option<u64> {
    let s = rustix::fs::statvfs(dir).ok()?;
    Some(s.f_bavail * s.f_frsize)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: Duration = Duration::from_secs(3600);

    fn lot(n: u8, gb: u64, age_h: u32, whole: bool, now: SystemTime) -> Lot {
        let print = format!("{n:016x}");
        Lot { dir: print.clone().into(), print, name: None, bytes: gb * 1_000_000_000, whole, changed: now - HOUR * age_h }
    }

    fn whose(queued: &[u8], ours: &[u8]) -> Whose {
        let names = |v: &[u8]| v.iter().map(|n| format!("{n:016x}")).collect();
        Whose { queued: names(queued), ours: names(ours) }
    }

    #[test]
    fn only_a_videos_own_folder_is_a_working_file() {
        assert_eq!(print_in("0123456789abcdef"), Some("0123456789abcdef"));
        assert_eq!(print_in("0123456789abcdef-0123456789ab"), Some("0123456789abcdef"));
        for other in ["vr", "serve", "reopened", "fusion-v1", "board.json", "0123456789ABCDEF", "0123456789abcde", "0123456789abcdef-old", "0123456789abcdef-"] {
            assert_eq!(print_in(other), None, "{other}");
        }
    }

    #[test]
    fn every_folder_is_counted_once_and_where_it_belongs() {
        let now = SystemTime::now();
        let mut lots = vec![
            lot(1, 4, 0, false, now),
            lot(2, 3, 5, true, now),
            lot(3, 2, 5, false, now),
            lot(4, 1, 0, true, now),
            lot(5, 6, 0, true, now),
        ];
        // a second view of the first video
        lots.push(lot(1, 1, 9, true, now));
        let first = lots[0].print.clone();
        let view = format!("{first}-0123456789ab");
        lots.last_mut().unwrap().dir = view.clone().into();
        let c = Census::take(lots, &whose(&[1], &[5]), None, now);
        let pile = |videos, gb: u64| Pile { videos, bytes: gb * 1_000_000_000 };
        assert_eq!(c.pile(Kind::Queue), pile(1, 5));
        assert_eq!(c.pile(Kind::Broken), pile(1, 2));
        assert_eq!(c.pile(Kind::Done), pile(2, 9), "one taken off just now is nobody else's");
        assert_eq!(c.pile(Kind::Recent), pile(1, 1));
        assert_eq!(c.total(), 17_000_000_000);
        assert_eq!(c.of(&first), 5_000_000_000);
        assert_eq!((c.folder(&first), c.folder(&view)), (4_000_000_000, 1_000_000_000));
        assert_eq!(c.folder(&format!("{first}-ffffffffffff")), 0, "a view nobody drafted yet");
        assert!(c.items.windows(2).all(|w| w[0].bytes >= w[1].bytes));
    }

    #[test]
    fn the_oldest_go_first_and_never_what_is_in_use() {
        let now = SystemTime::now();
        let lots = || vec![
            lot(1, 50, 900, true, now), // in the queue
            lot(2, 10, 3, true, now),
            lot(3, 10, 8, true, now),
            lot(4, 10, 5, false, now),
            lot(5, 10, 0, true, now), // somebody else's, for all we know
        ];
        let gone = |gb: u64| -> Vec<String> {
            over(lots(), &whose(&[1], &[]), gb * 1_000_000_000, now).into_iter().map(|l| l.print[15..].to_string()).collect()
        };
        assert!(gone(40).is_empty());
        assert_eq!(gone(39), ["3"]);
        assert_eq!(gone(20), ["3", "4"]);
        assert_eq!(gone(0), ["3", "4", "2"]);
    }

    #[test]
    fn freeing_space_keeps_what_somebody_drew() {
        let root = std::env::temp_dir().join(format!("goblin_files_{}", std::process::id()));
        let dir = root.join("0123456789abcdef");
        std::fs::create_dir_all(&dir).unwrap();
        for (name, n) in [("norm480-30-23-medium.mp4", 100), ("latents.i8", 1000), ("meta.json", 10), ("autocrop.json", 10), ("cuts.json", 10)] {
            std::fs::write(dir.join(name), vec![0u8; n]).unwrap();
        }
        std::fs::write(root.join("board.json"), "[]").unwrap();
        let had = lots(&root);
        assert_eq!((had.len(), had[0].bytes, had[0].whole), (1, 1100, true));
        assert!(strip(&dir));
        let has = lots(&root);
        assert_eq!((has[0].bytes, has[0].whole), (0, false));
        assert!(dir.join("autocrop.json").exists() && dir.join("cuts.json").exists());
        assert!(free_space(&dir.join("not/there/yet")).is_some_and(|b| b > 0));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
