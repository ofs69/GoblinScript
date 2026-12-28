//! Shared by the feature build script and lab process. Match inventory.revision,
//! ignoring only platform line endings. Reports and generated evidence are excluded.
use sha2::{Digest, Sha256};
use std::{fs, io, path::Path};

pub fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn fingerprint() -> io::Result<String> {
    fn collect(root: &Path, dir: &str, suffix: &str, list: &mut Vec<String>) -> io::Result<()> {
        for entry in fs::read_dir(root.join(dir))? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let key = format!("{dir}/{}", entry.file_name().to_string_lossy());
            if kind.is_dir() && dir.starts_with("src") {
                collect(root, &key, suffix, list)?;
            } else if kind.is_file() && key.ends_with(suffix) && !key.starts_with("ui_lab/report") {
                list.push(key);
            }
        }
        Ok(())
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut list = [
        "Cargo.toml",
        "Cargo.lock",
        "build.rs",
        "ui_lab/identity.rs",
        "ui_lab/guard.json",
    ]
    .map(str::to_string)
    .to_vec();
    for (dir, ext) in [
        ("src", ".rs"),
        ("languages", ".json"),
        ("assets/font", ".ttf"),
        ("ui_lab", ".py"),
    ] {
        collect(root, dir, ext, &mut list)?;
    }
    list.sort();
    let mut bytes = vec![];
    for key in list {
        let path = root.join(&key);
        bytes.extend(key.bytes());
        bytes.push(0);
        if key.ends_with(".ttf") {
            bytes.extend(fs::read(path)?);
        } else {
            bytes.extend(fs::read_to_string(path)?.replace("\r\n", "\n").bytes());
        }
    }
    Ok(sha(&bytes))
}
