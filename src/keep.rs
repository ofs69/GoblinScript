//! A copy of whatever a person put work into, before a draft is written over it.
//!
//! A script the goblins wrote and nobody touched can be made again, so it goes
//! without a copy. Anything else -- another program's script, a draft another
//! program saved, a draft with points set or taken out by hand -- cannot.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// How `write_styled` begins every file. Any other program that saves a script
/// lays its keys out in its own way, also when it carries our tags along.
const OURS: &[u8] = br#"{"version":"1.0","inverted":false,"range":100,"metadata":{"author":"GoblinScript v"#;

/// Whether a script is a draft as the goblins wrote it.
fn untouched(bytes: &[u8]) -> bool {
    bytes.starts_with(OURS)
        && serde_json::from_slice::<serde_json::Value>(bytes)
            .is_ok_and(|v| v["metadata"].get("edits").is_none() && v["actions"].is_array())
}

/// Copy a script to a name of its own beside it. One that has such a copy
/// already is not copied again.
pub fn set_aside(path: &Path) -> Result<PathBuf> {
    let now = std::fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
    copy_bytes(path, &now)
}

/// Back up a pending bench save before publishing it. A failure leaves the
/// script at its previous contents.
pub fn copy_bytes(path: &Path, now: &[u8]) -> Result<PathBuf> {
    let mut to = path.with_extension("funscript.bak");
    let mut n = 2;
    while to.exists() {
        if std::fs::read(&to).is_ok_and(|b| b == now) {
            return Ok(to);
        }
        to = path.with_extension(format!("funscript.bak{n}"));
        n += 1;
    }
    use std::io::Write;
    let mut file = std::fs::File::create_new(&to)
        .with_context(|| format!("could not keep a copy at {}", to.display()))?;
    file.write_all(now).and_then(|_| file.sync_all())
        .with_context(|| format!("could not finish the copy at {}", to.display()))?;
    Ok(to)
}

pub fn edited(path: &Path) -> bool {
    std::fs::read(path).is_ok_and(|bytes| !untouched(&bytes))
}

/// Before a draft goes to `path`: set aside what is there, if somebody put
/// work into it. `None` when there was nothing to keep.
pub fn work(path: &Path) -> Result<Option<PathBuf>> {
    match std::fs::read(path) {
        Ok(b) if untouched(&b) => Ok(None),
        Ok(_) => set_aside(path).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("could not read {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = r#"{"version":"1.0","inverted":false,"range":100,"metadata":{"author":"GoblinScript v0.6.0","tags":["ai-generated"],"model":"m","settings":""},"actions":[{"at":0,"pos":10}]}"#;

    #[test]
    fn an_unwritable_backup_leaves_the_original_alone() {
        let dir = std::env::temp_dir().join(format!("gs-backup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // The script fits in a 255-byte component. Its backup name cannot.
        let path = dir.join(format!("{}.funscript", "x".repeat(243)));
        std::fs::write(&path, b"hand edits").unwrap();
        assert!(work(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"hand edits");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Only what can be made again goes without a copy, and nothing is ever
    /// kept twice.
    #[test]
    fn work_is_kept_and_a_draft_is_not() {
        let dir = std::env::temp_dir().join(format!("goblin-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("clip.funscript");
        assert!(work(&f).unwrap().is_none(), "there is nothing yet");
        std::fs::write(&f, DRAFT).unwrap();
        assert!(work(&f).unwrap().is_none(), "an untouched draft");

        let edited = DRAFT.replace(r#""settings":"""#, r#""settings":"","edits":{"pins":[{"at":0,"pos":10}],"cuts":[]}"#);
        // the same draft as another program would save it, our tags and all
        let v: serde_json::Value = serde_json::from_str(DRAFT).unwrap();
        let elsewhere = serde_json::to_string_pretty(&v).unwrap();
        let mut names = Vec::new();
        for theirs in [r#"{"actions":[{"at":0,"pos":10}]}"#, &edited, &elsewhere, "not a script", &DRAFT[..150]] {
            std::fs::write(&f, theirs).unwrap();
            let kept = work(&f).unwrap().expect("a copy");
            assert_eq!(std::fs::read_to_string(&kept).unwrap(), theirs);
            assert_eq!(work(&f).unwrap().unwrap(), kept, "kept twice");
            assert!(!names.contains(&kept));
            names.push(kept);
        }
        assert_eq!(names[0].file_name().unwrap(), "clip.funscript.bak");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
