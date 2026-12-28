//! Opt-in lab. This entry point runs before the normal CLI, logger, engine or preferences.
use super::*;
use anyhow::{ensure, Context as _};
use clap::Parser;
use gpui::{
    AnyWindowHandle, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, PlatformInput,
};
use std::fs;
use std::path::Path;
mod fixtures;
#[path = "../../../ui_lab/identity.rs"]
mod identity;
pub(crate) use fixtures::*;
pub(crate) use fixtures::{crop, Instant};
use std::cell::RefCell;
use std::collections::BTreeMap;

thread_local! {
    static BOUNDS: RefCell<BTreeMap<String, [f32;8]>> = const { RefCell::new(BTreeMap::new()) };
    /// What was painted, the lowest first.
    static ORDER: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}
/// Whether `id` is there and `under`, if that is there too, lies below it.
fn above(id: &str, under: &str) -> bool {
    ORDER.with_borrow(|o| {
        let at = |id: &str| o.iter().rposition(|k| k == id);
        at(id).is_some() && at(id) > at(under)
    })
}
pub(super) fn mark(id: &str, b: Bounds<Pixels>, w: &Window) {
    let c = w.content_mask().bounds;
    let v = [
        b.left(),
        b.top(),
        b.size.width,
        b.size.height,
        c.left(),
        c.top(),
        c.right(),
        c.bottom(),
    ]
    .map(f32::from);
    BOUNDS.with_borrow_mut(|map| {
        map.insert(id.to_string(), v);
    });
    ORDER.with_borrow_mut(|o| o.push(id.to_string()));
}
pub(super) fn marker(id: String) -> impl IntoElement {
    gpui::canvas(|_, _, _| (), move |b, _, w, _| mark(&id, b, w))
        .absolute()
        .inset_0()
}

mod evidence;
mod host;
mod review;
mod runner;
mod sheets;
mod target;
#[cfg(test)]
mod tests;
use host::Driver;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::AtomicUsize;
pub(super) use target::post_shell;
use target::Target;

thread_local! {
    pub(super) static TOOLTIP: RefCell<Option<String>> = const { RefCell::new(None) };
    pub(super) static INPUT: RefCell<Option<gpui::ElementInputHandler<input::Line>>> = const { RefCell::new(None) };
}
static SESSION: OnceLock<PathBuf> = OnceLock::new();
static SERIAL: AtomicUsize = AtomicUsize::new(0);

fn home() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(".ui-lab")
}
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("ui-lab")
}
pub(crate) fn work() -> PathBuf {
    SESSION
        .get()
        .expect("lab context must be isolated before startup")
        .join(SERIAL.load(Ordering::Relaxed).to_string())
}

#[derive(Parser, Debug, Default)]
#[command(
    name = "ui-lab",
    about = "GoblinScript isolated GPUI suite. This binary cannot launch the normal application."
)]
struct Args {
    /// Unique evidence set name under .ui-lab/runs
    #[arg(long)]
    lab: String,
    /// Internal entry for the developer CLI. Read the selected cases from stdin.
    #[arg(long, hide = true)]
    quick: Option<Quick>,
    /// Exact case(s), comma separated
    #[arg(long, value_delimiter = ',')]
    id: Vec<String>,
    /// Screen(s), comma separated
    #[arg(long, value_delimiter = ',')]
    screen: Vec<String>,
    /// Matrix row(s), comma separated
    #[arg(long, value_delimiter = ',')]
    display: Vec<String>,
    /// Replay failures and blocks from this prior set
    #[arg(long)]
    failures: Option<String>,
    /// Stop after this zero-based step, including the initial frame
    #[arg(long)]
    through: Option<usize>,
    /// Stream every checkpoint to stdout
    #[arg(long)]
    verbose: bool,
    /// Open an existing set in the in-app reviewer
    #[arg(long)]
    review: bool,
    /// Exercise the reviewer in a hidden GPUI window with a disposable journal
    #[arg(long)]
    review_test: bool,
    /// Render a GPUI review book of exact-frame groups for this set
    #[arg(long)]
    sheets: bool,
    /// Render a GPUI before, actual and pixel difference strip per transition
    #[arg(long)]
    comparisons: bool,
    /// Compare the same checkpoints from another run instead of adjacent steps
    #[arg(long, requires = "comparisons")]
    against: Option<String>,
    /// Import explicit page and tile decisions from .ui-lab/annotations/NAME.json
    #[arg(long)]
    record: Option<String>,
    /// Decode and verify every image and export current review states
    #[arg(long)]
    verify: bool,
}

#[derive(Clone, Deserialize, Serialize, Debug)]
struct Display {
    id: String,
    os: String,
    renderer: String,
    width: u32,
    height: u32,
    scale: f32,
    zoom: Option<f32>,
    lang: String,
    motion: bool,
}
impl Display {
    fn dims(&self) -> gpui::Size<Pixels> {
        size(raw(self.width as f32), raw(self.height as f32))
    }
}
#[derive(Clone, Deserialize, Serialize)]
struct Case {
    id: String,
    screen: String,
    source: String,
    entry: String,
    fixture: String,
    precondition: String,
    expected: String,
    displays: Vec<String>,
    steps: Vec<Step>,
}
#[derive(Clone, Deserialize, Serialize)]
struct Step {
    input: String,
    checks: Vec<(String, String, Value)>,
    checkpoint: Option<String>,
}
#[derive(Deserialize)]
struct Registry {
    revision: String,
    seed: u64,
    matrix: Vec<Display>,
    cases: Vec<Case>,
}
impl Registry {
    fn fresh(&self) -> Result<bool> {
        let built = env!("UI_LAB_SOURCE");
        Ok(self
            .revision
            .rsplit_once("+source.")
            .is_some_and(|(_, v)| v == built)
            && identity::fingerprint()? == built)
    }
}
#[derive(Serialize, Deserialize)]
struct LiveStep {
    index: usize,
    input: String,
    frame: Option<String>,
    checks: Value,
}

struct Suite {
    rows: Vec<(Display, Case)>,
    path: PathBuf,
    verbose: bool,
    through: Option<usize>,
    quick: Option<Quick>,
}

#[derive(Debug, Clone, Copy, PartialEq, clap::ValueEnum)]
enum Quick {
    Inspect,
    Compare,
    Check,
}

fn safe(s: &str) -> Result<&str> {
    ensure!(
        !s.is_empty()
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
        "invalid run name"
    );
    Ok(s)
}
fn isolate() -> Result<()> {
    let base = home();
    fs::create_dir_all(&base)?;
    ensure!(
        base.canonicalize()?
            .starts_with(Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize()?),
        "evidence root outside repository"
    );
    for sub in ["runs", "work", "frames", "decisions", "annotations"] {
        let d = base.join(sub);
        fs::create_dir_all(&d)?;
        ensure!(
            d.canonicalize()? == base.canonicalize()?.join(sub),
            "unexpected redirect in {sub}"
        );
    }
    let dir = base.join("work").join(format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&dir)?;
    enter(dir)
}
fn enter(dir: PathBuf) -> Result<()> {
    std::env::set_current_dir(&dir)?;
    SESSION.set(dir).unwrap();
    Ok(())
}

fn run(args: &Args, path: PathBuf, rows: Vec<(Display, Case)>) -> Result<()> {
    let total = rows.len();
    let mut batches = BTreeMap::<_, Vec<_>>::new();
    for (d, c) in rows {
        batches.entry(d.renderer.clone()).or_default().push((d, c));
    }
    let (mut failed, mut blocked) = (0, 0);
    for (renderer, rows) in batches.into_iter().rev() {
        let suite = Suite {
            rows,
            path: path.clone(),
            verbose: args.verbose,
            through: args.through,
            quick: args.quick,
        };
        let (failures, blocks) = host::launch(renderer == "wgpu", suite)?;
        failed += failures;
        blocked += blocks;
    }
    if args.quick == Some(Quick::Check) {
        let passed = total - failed - blocked;
        let summary = format!("{passed} passed, {failed} failed, {blocked} blocked");
        ensure!(passed == total, "{summary}");
        println!("{summary}");
    }
    Ok(())
}

pub(crate) fn start() -> Result<()> {
    let mut args = Args::parse();
    safe(&args.lab)?;
    if args.quick.is_some() {
        // The CLI owns this temporary directory. Don't open the audit store.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize()?;
        let dir = workspace().join(&args.lab);
        ensure!(
            dir.canonicalize()? == root.join("target").join("ui-lab").join(&args.lab),
            "redirected lab workspace"
        );
        enter(dir.clone())?;
        let (seed, rows): (u64, Vec<(Display, Case)>) =
            serde_json::from_reader(std::io::stdin().lock())?;
        ensure!(!rows.is_empty(), "no cases selected");
        for (d, c) in &rows {
            ensure!(
                d.os == std::env::consts::OS,
                "snapshot belongs to another OS"
            );
            safe(&d.id)?;
            for part in c.id.split('.') {
                safe(part)?;
            }
        }
        std::env::set_var("SEED", seed.to_string());
        return run(&args, dir, rows);
    }
    isolate()?;
    let operations = [
        args.review,
        args.review_test,
        args.sheets,
        args.comparisons,
        args.record.is_some(),
        args.verify,
    ];
    if operations.iter().any(|b| *b) {
        ensure!(
            operations.iter().filter(|b| **b).count() == 1,
            "select one reviewer operation"
        );
        fs::create_dir(work())?;
        let book = evidence::Book::open(&args)?;
        return if args.verify {
            book.verify()
        } else if args.sheets {
            sheets::render(&book)
        } else if args.comparisons {
            let other = args
                .against
                .take()
                .map(|name| {
                    args.lab = name;
                    evidence::Book::open(&args)
                })
                .transpose()?;
            sheets::compare(&book, other.as_ref())
        } else if let Some(name) = &args.record {
            sheets::record(book, safe(name)?)
        } else {
            review::open(book, args.review_test)
        };
    }
    let bytes = fs::read(workspace().join("registry.json"))
        .context("generate the registry with ui_lab/inventory.py first")?;
    let reg: Registry = serde_json::from_slice(&bytes)?;
    ensure!(
        reg.fresh()?,
        "sources, registry and binary differ. Run inventory.py and rebuild with --features ui-lab"
    );
    std::env::set_var("SEED", reg.seed.to_string());
    let mut previous = Vec::new();
    if let Some(name) = &args.failures {
        let s = fs::read_to_string(home().join("runs").join(safe(name)?).join("results.jsonl"))?;
        for l in s.lines() {
            let r: Value = serde_json::from_str(l)?;
            if r["status"] != "pass" {
                previous.push((r["display"].clone(), r["id"].clone()));
            }
        }
        ensure!(!previous.is_empty(), "no previous failures");
    }
    let mut rows = Vec::new();
    for cfg in &reg.matrix {
        if cfg.os != std::env::consts::OS
            || (!args.display.is_empty() && !args.display.contains(&cfg.id))
        {
            continue;
        }
        for c in &reg.cases {
            if !c.displays.contains(&cfg.id)
                || (!args.screen.is_empty() && !args.screen.contains(&c.screen))
                || (!args.id.is_empty() && !args.id.contains(&c.id))
            {
                continue;
            }
            if !previous.is_empty() && !previous.contains(&(json!(cfg.id), json!(c.id))) {
                continue;
            }
            rows.push((cfg.clone(), c.clone()));
        }
    }
    ensure!(!rows.is_empty(), "no matching cases on this OS");
    let path = home().join("runs").join(&args.lab);
    fs::create_dir(&path).context("use a fresh evidence name, existing results are immutable")?;
    fs::write(path.join("registry.json"), &bytes)?;
    let head = json!({"revision":reg.revision,"registry":blake3::hash(&bytes).to_hex().as_str(),
        "binary":blake3::hash(&fs::read(std::env::current_exe()?)?).to_hex().as_str(),
        "seed":reg.seed,"platform":std::env::consts::OS,"arch":std::env::consts::ARCH,"gpui":"0.3.0",
        "source_sha256":env!("UI_LAB_SOURCE"),"registry_sha256":identity::sha(&bytes),
        "started_ms":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),
        "args":std::env::args().skip(1).collect::<Vec<_>>(),
        "planned":rows.len()});
    fs::write(path.join("run.json"), serde_json::to_vec_pretty(&head)?)?;
    run(&args, path, rows)
}
