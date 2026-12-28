//! Evidence is immutable. A review names a run, a checkpoint and its exact content.
//! A baseline is a separate, deliberately accepted image for the same display.
use super::*;
use image::RgbaImage;
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Write};

pub fn digest(value: impl AsRef<[u8]>) -> String {
    blake3::hash(value.as_ref()).to_hex().to_string()
}
pub fn hash(data: &impl Serialize) -> String {
    digest(serde_json::to_vec(data).expect("serializable evidence"))
}
pub fn read<T: serde::de::DeserializeOwned>(p: PathBuf) -> Result<T> {
    Ok(serde_json::from_slice(
        &fs::read(&p).with_context(|| format!("reading {p:?}"))?,
    )?)
}
pub fn load(name: &str) -> Result<RgbaImage> {
    let file = name
        .strip_prefix("frames/")
        .context("invalid image location")?;
    ensure!(
        file.ends_with(".png")
            && file
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.')),
        "bad frame name"
    );
    let path = home().join(name);
    ensure!(
        path.canonicalize()?.parent() == Some(&home().join("frames").canonicalize()?),
        "redirected frame"
    );
    let frame = image::open(path)?.into_rgba8();
    let expected = format!(
        "{}-{}x{}.png",
        digest(frame.as_raw()),
        frame.width(),
        frame.height()
    );
    ensure!(expected == file, "stale or corrupt evidence {file}");
    Ok(frame)
}
pub fn texture(img: &RgbaImage) -> Arc<gpui::RenderImage> {
    let mut px = img.as_raw().clone();
    for p in px.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    player::picture(px, img.width() as usize, img.height() as usize).unwrap()
}
pub fn difference(a: &RgbaImage, b: &RgbaImage) -> (RgbaImage, u64) {
    let (w, h) = (a.width().max(b.width()), a.height().max(b.height()));
    let mut count = 0;
    let diff = RgbaImage::from_fn(w, h, |x, y| {
        let v = match (a.get_pixel_checked(x, y), b.get_pixel_checked(x, y)) {
            (Some(p), Some(q)) => {
                p.0.iter()
                    .zip(q.0)
                    .map(|(i, j)| i.abs_diff(j))
                    .max()
                    .unwrap()
            }
            _ => 255,
        };
        if v == 0 {
            image::Rgba([13, 19, 30, 255])
        } else {
            count += 1;
            image::Rgba([v.saturating_mul(4).max(64), v, 49, 255])
        }
    });
    (diff, count)
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Decision {
    pub run: String,
    pub key: String,
    pub token: String,
    pub frame: String,
    pub action: String,
    pub note: String,
    pub reviewer: String,
    pub at_ms: u128,
}
pub struct Point {
    pub key: String,
    pub token: String,
    pub input: String,
    pub frame: Option<String>,
    pub state: Value,
    pub checks: Value,
    pub current: bool,
    pub decision: Option<Decision>,
    pub baseline: Option<Decision>,
}
impl Point {
    pub fn status(&self) -> &str {
        let Some(d) = &self.decision else {
            return "pending";
        };
        if !self.current || d.token != self.token || Some(&d.frame) != self.frame.as_ref() {
            "stale"
        } else {
            &d.action
        }
    }
    pub fn baseline_state(&self) -> &str {
        match &self.baseline {
            None => "none",
            Some(d)
                if self.current
                    && d.token == self.token
                    && Some(&d.frame) == self.frame.as_ref() =>
            {
                "approved"
            }
            Some(_) => "stale",
        }
    }
    pub fn visual(&self) -> bool {
        self.frame.is_some()
    }
    pub fn reviewed(&self) -> bool {
        matches!(self.status(), "ok" | "issue")
    }
}
pub struct Record {
    pub case: Case,
    pub display: Display,
    pub status: String,
    pub error: Option<String>,
    pub points: Vec<Point>,
}
pub struct Book {
    pub records: Vec<Record>,
    pub path: PathBuf,
    pub run: String,
    pub journal: PathBuf,
    pub planned: usize,
    pub registry: String,
    pub required: usize,
}

impl Book {
    pub fn open(args: &Args) -> Result<Self> {
        let dir = home().join("runs");
        let path = dir.join(safe(&args.lab)?);
        ensure!(
            path.canonicalize()?.parent() == Some(&dir.canonicalize()?),
            "redirected run"
        );
        let meta: Value = read(path.join("run.json"))?;
        let registry = fs::read(path.join("registry.json"))?;
        let frozen = digest(&registry);
        ensure!(meta["registry"] == frozen, "registry snapshot changed");
        let reg: Registry = serde_json::from_slice(&registry)?;
        ensure!(
            meta["revision"] == reg.revision && meta["seed"] == reg.seed,
            "inconsistent run identity"
        );
        // The entire audit plan is frozen with the run. Archived sets remain
        // readable even after a clean build removes the local working copy.
        let current = workspace().join("registry.json");
        let same = reg.fresh()? && current.try_exists()? && fs::read(current)? == registry;
        let mut records = vec![];
        let journal = if args.review_test {
            work().join("test.jsonl")
        } else {
            home().join("decisions/events.jsonl")
        };
        let (mut decisions, mut approved) = (HashMap::new(), HashMap::new());
        if journal.exists() {
            for l in BufReader::new(fs::File::open(&journal)?).lines() {
                let d: Decision = serde_json::from_str(&l?)?;
                ensure!(
                    matches!(d.action.as_str(), "approve" | "ok" | "issue" | "pending")
                        && (d.action != "issue" || !d.note.trim().is_empty()),
                    "invalid decision in journal"
                );
                if d.action == "approve" {
                    approved.insert(d.key.clone(), d);
                } else if d.run == args.lab {
                    decisions.insert(d.key.clone(), d);
                }
            }
        }
        let mut seen = BTreeSet::new();
        let mut required = 0;
        for l in BufReader::new(fs::File::open(path.join("results.jsonl"))?).lines() {
            let row: Value = serde_json::from_str(&l?)?;
            let case = reg
                .cases
                .iter()
                .find(|c| row["id"] == c.id)
                .context("unknown scenario")?
                .clone();
            let display = reg
                .matrix
                .iter()
                .find(|d| row["display"] == d.id)
                .context("unknown display")?
                .clone();
            ensure!(
                row["screen"] == case.screen && meta["platform"] == display.os,
                "case or platform mismatch"
            );
            ensure!(
                case.displays.contains(&display.id)
                    && seen.insert((display.id.clone(), case.id.clone())),
                "invalid or duplicate pair"
            );
            if !args.id.is_empty() && !args.id.contains(&case.id)
                || !args.screen.is_empty() && !args.screen.contains(&case.screen)
                || !args.display.is_empty() && !args.display.contains(&display.id)
            {
                continue;
            }
            let scenario = hash(&(&reg.revision, reg.seed, &case, &display));
            let mut points = vec![];
            let mut failed = false;
            let mut previous = &Value::Null;
            required += case.steps.iter().filter(|s| s.checkpoint.is_some()).count();
            for (i, s) in row["steps"]
                .as_array()
                .context("missing steps")?
                .iter()
                .enumerate()
            {
                let spec = case.steps.get(i).context("extra result")?;
                let key = format!("{}/{}/{i}", display.id, case.id);
                let frame = s["frame"].as_str().map(String::from);
                ensure!(
                    s["index"] == i
                        && s["input"] == spec.input
                        && s["checkpoint"] == json!(spec.checkpoint)
                        && frame.is_some() == spec.checkpoint.is_some(),
                    "step mismatch at {key}"
                );
                let checks = s["checks"].clone();
                let expected: Vec<_> = spec
                    .checks
                    .iter()
                    .map(|test| runner::check(&s["state"], previous, test))
                    .collect();
                ensure!(
                    checks == json!(expected),
                    "assertion record mismatch at {key}"
                );
                failed |= expected.iter().any(|q| q["pass"] == false);
                previous = &s["state"];
                let op = spec.input.split(':').next().unwrap();
                if !matches!(op, "start" | "wait" | "resize" | "worker") {
                    ensure!(
                        s["dispatched"].as_array().is_some_and(|a| !a.is_empty()),
                        "no event trace at {key}"
                    );
                }
                if frame.is_some() {
                    ensure!(
                        s["state"]["ready"] == true
                            && s["bounds"].as_object().is_some_and(|b| !b.is_empty()),
                        "missing readiness or selectors at {key}"
                    );
                }
                let mut observation = s.clone();
                observation.as_object_mut().unwrap().remove("elapsed_ms");
                let token = hash(&(&scenario, &observation));
                points.push(Point {
                    decision: decisions.remove(&key),
                    baseline: approved.remove(&key),
                    key,
                    token,
                    input: spec.input.clone(),
                    frame,
                    state: s["state"].clone(),
                    checks,
                    current: same,
                });
            }
            let done = points.len() == case.steps.len();
            ensure!(
                done == row["error"].is_null()
                    && row["stopped_at"] == json!(case.steps.get(points.len())),
                "inconsistent termination at {}/{}",
                display.id,
                case.id
            );
            let status = if !done {
                "blocked"
            } else if failed {
                "fail"
            } else {
                "pass"
            };
            ensure!(
                row["status"] == status,
                "incorrect status at {}/{}",
                display.id,
                case.id
            );
            records.push(Record {
                case,
                display,
                status: status.into(),
                error: row["error"].as_str().map(String::from),
                points,
            });
        }
        ensure!(!records.is_empty(), "no records matched");
        Ok(Book {
            records,
            path,
            run: args.lab.clone(),
            journal,
            planned: meta["planned"].as_u64().unwrap_or_default() as usize,
            registry: frozen,
            required,
        })
    }
    pub fn count(&self) -> (usize, usize) {
        let mut n = 0;
        let mut reviewed = 0;
        for p in self
            .records
            .iter()
            .flat_map(|r| &r.points)
            .filter(|p| p.visual())
        {
            n += 1;
            reviewed += p.reviewed() as usize;
        }
        (reviewed, n)
    }
    pub fn decide(
        &mut self,
        case: usize,
        step: usize,
        action: &str,
        note: &str,
        reviewer: &str,
    ) -> Result<()> {
        let rec = &mut self.records[case];
        let p = &mut rec.points[step];
        ensure!(p.current, "registry has changed, rerun first");
        ensure!(
            matches!(action, "approve" | "ok" | "issue" | "pending"),
            "invalid decision"
        );
        ensure!(
            action != "issue" || !note.trim().is_empty(),
            "enter an issue annotation"
        );
        let frame = p.frame.as_ref().context("no image at this step")?;
        if action == "approve" {
            ensure!(
                p.status() == "ok" && rec.status == "pass",
                "requires a passing run and a current OK review"
            );
        }
        let event = Decision {
            key: p.key.clone(),
            token: p.token.clone(),
            run: self.run.clone(),
            frame: frame.clone(),
            action: action.into(),
            note: note.trim().into(),
            reviewer: reviewer.into(),
            at_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis(),
        };
        let mut bytes = serde_json::to_vec(&event)?;
        bytes.push(b'\n');
        let mut file = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&self.journal)?;
        file.write_all(&bytes)?;
        file.flush()?;
        if action == "approve" {
            p.baseline = Some(event)
        } else {
            p.decision = Some(event)
        }
        Ok(())
    }
    pub fn verify(&self) -> Result<()> {
        ensure!(
            self.records.len() == self.planned,
            "partial result set or active filter, verify the whole run"
        );
        let mut images = HashMap::new();
        let mut files = BTreeMap::new();
        let mut records = vec![];
        for r in &self.records {
            for p in r.points.iter().filter(|p| p.visual()) {
                let name = p.frame.as_ref().unwrap();
                if !images.contains_key(name) {
                    images.insert(name.clone(), load(name)?.dimensions());
                    files.insert(name.clone(), identity::sha(&fs::read(home().join(name))?));
                }
                let pixels = |q: &str| {
                    (p.state[q].as_f64().unwrap_or_default()
                        * p.state["scale"].as_f64().unwrap_or_default())
                    .round() as u32
                };
                ensure!(
                    images[name] == (pixels("width"), pixels("height")),
                    "viewport mismatch at {}",
                    p.key
                );
                records.push(json!({"key":p.key,"token":p.token,"current":p.current,
                    "frame":name,"review":p.status(),"baseline":p.baseline_state(),"decision":p.decision,
                    "reference":p.baseline}));
            }
        }
        let (reviewed, n) = self.count();
        let rows = fs::read(self.path.join("results.jsonl"))?;
        let journal = if self.journal.exists() {
            fs::read(&self.journal)?
        } else {
            vec![]
        };
        let out = json!({"run":self.run,"registry":self.registry,"images":images.len(),"checkpoints":records,
            "results_sha256": identity::sha(&rows), "journal_sha256": identity::sha(&journal),
            "png_sha256": files, "reviewed": reviewed, "captured": n, "required": self.required});
        fs::write(self.path.join("verified.json"), serde_json::to_vec(&out)?)?;
        println!(
            "{} validated PNGs, {n}/{} captured, {reviewed} reviewed",
            images.len(),
            self.required
        );
        Ok(())
    }
}
