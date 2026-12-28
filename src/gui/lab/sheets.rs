//! GPUI presentation mode. A tile represents only the explicitly enumerated
//! observations in that book. Repeated pixels never imply a decision.
use super::evidence::{self, Book};
use super::*;
use gpui::{canvas, rgb, RenderImage};
use std::collections::{BTreeSet, HashMap};

const COUNT: usize = 6;
const W: f32 = 888.;
const H: f32 = 562.;
type Row = Vec<(String, Arc<RenderImage>, f32)>;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Tile {
    image: String,
    keys: Vec<String>,
    tokens: Vec<String>,
}
#[derive(Serialize, Deserialize)]
struct Page {
    page: usize,
    image: String,
    signature: String,
    tiles: Vec<Tile>,
}
struct Sheet(Row);
impl Render for Sheet {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut page = div().flex().flex_wrap().bg(rgb(0x0d1522)).size_full();
        for (caption, tex, ratio) in self.0.clone() {
            page = page.child(
                div()
                    .flex()
                    .flex_col()
                    .p(raw(4.))
                    .w(raw(W + 8.))
                    .h(raw(H + 40.))
                    .child(
                        div()
                            .h(raw(32.))
                            .flex()
                            .items_center()
                            .text_color(rgb(0xadd5ff))
                            .text_size(raw(16.))
                            .child(caption),
                    )
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |b, _, w, _| player::paint(w, player::fit(b, ratio), tex),
                        )
                        .w(raw(W))
                        .h(raw(H)),
                    ),
            );
        }
        page
    }
}
fn groups(book: &Book) -> Vec<Tile> {
    let mut groups = Vec::<Tile>::new();
    let mut index = HashMap::new();
    for p in book.records.iter().flat_map(|r| &r.points) {
        let Some(image) = &p.frame else { continue };
        let pos = *index.entry(image).or_insert_with(|| {
            groups.push(Tile {
                image: image.clone(),
                keys: vec![],
                tokens: vec![],
            });
            groups.len() - 1
        });
        groups[pos].keys.push(p.key.clone());
        groups[pos].tokens.push(p.token.clone());
    }
    groups
}
fn sign(book: &Book, tiles: &[Tile], path: &Path) -> Result<String> {
    Ok(evidence::hash(&(
        &book.run,
        &book.registry,
        evidence::digest(fs::read(path)?),
        tiles,
    )))
}

fn canvas_size(cols: usize, rows: usize) -> gpui::Size<Pixels> {
    size(raw((W + 8.) * cols as f32), raw((H + 40.) * rows as f32))
}
fn window(app: &mut HeadlessAppContext, cols: usize, rows: usize) -> Result<AnyWindowHandle> {
    let window = app.open_window(canvas_size(cols, rows), |_, cx| cx.new(|_| Sheet(vec![])))?;
    app.simulate_window_scale_factor_change(window.into(), 1.);
    Ok(window.into())
}
fn present(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    draw: Row,
    path: &Path,
) -> Result<()> {
    let frame = app.update_window(window, |v, w, cx| {
        v.downcast::<Sheet>().unwrap().update(cx, |v, cx| {
            for (_, img, _) in std::mem::replace(&mut v.0, draw) {
                let _ = w.drop_image(img);
            }
            cx.notify();
        });
        skin::set_zoom(1., w);
        w.refresh();
        w.draw(cx).clear(cx);
        w.render_to_image()
    })??;
    let expected = app.update_window(window, |_, w, _| w.viewport_size())?;
    ensure!(
        frame.dimensions()
            == (
                f32::from(expected.width) as u32,
                f32::from(expected.height) as u32
            )
            && frame.pixels().any(|a| a != frame.get_pixel(0, 0)),
        "unexpected sheet pixels"
    );
    runner::encode(frame, path)
}

pub fn compare(book: &Book, other: Option<&Book>) -> Result<()> {
    let dir = match other {
        None => book.path.join("comparisons"),
        Some(replay) => {
            ensure!(
                book.run != replay.run && book.registry == replay.registry,
                "need a distinct run of this inventory"
            );
            book.path.join(format!("against-{}", replay.run))
        }
    };
    fs::create_dir_all(&dir)?;
    let mut host = host::headless()?;
    let app = &mut host.app;
    let win = window(app, 3, 1)?;
    let mut n = 0;
    let mut checked = 0;
    let mut changes = BTreeMap::new();
    for r in &book.records {
        let prior = if let Some(replay) = other {
            let item = replay
                .records
                .iter()
                .find(|p| p.display.id == r.display.id && p.case.id == r.case.id)
                .with_context(|| format!("missing replay {}/{}", r.display.id, r.case.id))?;
            ensure!(
                item.points.len() == r.points.len(),
                "different step counts for {}/{}",
                r.display.id,
                r.case.id
            );
            Some(item)
        } else {
            None
        };
        for (i, b) in r.points.iter().enumerate() {
            let a = if let Some(item) = prior {
                &item.points[i]
            } else if i > 0 {
                &r.points[i - 1]
            } else {
                continue;
            };
            let (Some(left), Some(right)) = (&a.frame, &b.frame) else {
                continue;
            };
            checked += 1;
            // A repeat uses the same checkpoint from two runs. Keep exact matches
            // in the count while avoiding thousands of identical comparison strips.
            if other.is_some() && left == right {
                continue;
            }
            let first = evidence::load(left)?;
            let second = evidence::load(right)?;
            let (delta, count) = evidence::difference(&first, &second);
            let mut row = vec![];
            let (prev, actual) = other.map_or(("Before", "Actual"), |replay| {
                (replay.run.as_str(), book.run.as_str())
            });
            for (caption, img) in [
                (format!("{prev}    {}    {}", a.key, a.input), first),
                (format!("{actual}    {}    {}", b.key, b.input), second),
                (format!("RGBA difference    {count} changed pixels"), delta),
            ] {
                row.push((
                    caption,
                    evidence::texture(&img),
                    img.width() as f32 / img.height() as f32,
                ));
            }
            let image = format!("{}--{}--{i}.png", r.display.id, r.case.id);
            present(app, win, row, &dir.join(&image))?;
            changes.insert(
                b.key.clone(),
                json!({"changed_pixels":count,"left":left,"right":right,"image":image}),
            );
            n += 1;
        }
    }
    ensure!(checked > 0, "no pairs in selection");
    if let Some(replay) = other {
        fs::write(
            dir.join("index.json"),
            serde_json::to_vec_pretty(
                &json!({"run":book.run,"against":replay.run,"checked":checked,"different":changes}),
            )?,
        )?;
    }
    println!("{n} GPUI comparison strips for {checked} pairs");
    Ok(())
}

pub fn render(book: &Book) -> Result<()> {
    ensure!(
        book.records.len() == book.planned,
        "render the whole set without filters"
    );
    let dir = book.path.join("sheets");
    fs::create_dir_all(&dir)?;
    let mut host = host::headless()?;
    let app = &mut host.app;
    let window = window(app, 2, 3)?;
    let tiles = groups(book);
    let mut pages = vec![];
    for (i, p) in tiles.chunks(COUNT).enumerate() {
        let page = i + 1;
        let mut draw = vec![];
        for (j, tile) in p.iter().enumerate() {
            let img = evidence::load(&tile.image)?;
            let caption = format!(
                "{page:03}.{}    {}    {}×{}    ×{}",
                j + 1,
                tile.keys[0],
                img.width(),
                img.height(),
                tile.keys.len()
            );
            draw.push((
                caption,
                evidence::texture(&img),
                img.width() as f32 / img.height() as f32,
            ));
        }
        let image = format!("{page:03}.png");
        let path = dir.join(&image);
        present(app, window, draw, &path)?;
        let signature = sign(book, p, &path)?;
        pages.push(Page {
            page,
            image,
            signature,
            tiles: p.to_vec(),
        });
        if page % 10 == 0 {
            println!("Sheet {page}/{}", tiles.len().div_ceil(COUNT));
        }
    }
    fs::write(dir.join("index.json"), serde_json::to_vec_pretty(&pages)?)?;
    println!(
        "{} explicit tiles in {} GPUI pages",
        tiles.len(),
        pages.len()
    );
    Ok(())
}

#[derive(Deserialize)]
struct Ballot {
    run: String,
    reviewer: String,
    pages: Vec<Votes>,
}
#[derive(Deserialize)]
struct Votes {
    page: usize,
    signature: String,
    marks: Vec<(String, String)>,
    #[serde(default)]
    exceptions: BTreeMap<String, (String, String)>,
}

pub fn record(mut book: Book, name: &str) -> Result<()> {
    let dir = book.path.join("sheets");
    ensure!(
        book.records.len() == book.planned,
        "record the whole set without filters"
    );
    let pages: Vec<Page> = evidence::read(dir.join("index.json"))?;
    let notes: Ballot = evidence::read(home().join("annotations").join(format!("{name}.json")))?;
    ensure!(
        notes.run == book.run && !notes.reviewer.trim().is_empty() && !notes.pages.is_empty(),
        "wrong set or no author / decisions"
    );
    let actual = groups(&book);
    let mut pos = HashMap::new();
    for (i, r) in book.records.iter().enumerate() {
        for (j, p) in r.points.iter().enumerate() {
            ensure!(p.current, "stale registry, rerun first");
            pos.insert(p.key.clone(), (i, j));
        }
    }
    let mut checked = BTreeSet::new();
    let mut queue = vec![];
    for mut v in notes.pages {
        ensure!(v.page > 0 && checked.insert(v.page), "bad or repeated page");
        let page = pages.get(v.page - 1).context("unknown page")?;
        let path = dir.join(format!("{:03}.png", v.page));
        ensure!(
            v.signature == page.signature
                && page.signature == sign(&book, &page.tiles, &path)?
                && actual.chunks(COUNT).nth(v.page - 1) == Some(page.tiles.as_slice()),
            "page {} has changed",
            v.page
        );
        ensure!(
            page.tiles.len() == v.marks.len(),
            "each tile needs its own decision"
        );
        for (tile, (action, comment)) in page.tiles.iter().zip(v.marks) {
            ensure!(
                matches!(action.as_str(), "ok" | "issue" | "pending") && !comment.trim().is_empty(),
                "missing decision or annotation"
            );
            for k in &tile.keys {
                let (i, j) = pos[k];
                let (decision, note) = v
                    .exceptions
                    .remove(k)
                    .unwrap_or_else(|| (action.clone(), comment.clone()));
                ensure!(
                    matches!(decision.as_str(), "ok" | "issue" | "pending")
                        && !note.trim().is_empty(),
                    "invalid individual override"
                );
                queue.push((i, j, decision, format!("[{:03}] {}", v.page, note)));
            }
        }
        ensure!(v.exceptions.is_empty(), "exception outside selected page");
    }
    for (i, j, action, note) in &queue {
        book.decide(*i, *j, action, note, &notes.reviewer)?;
    }
    println!(
        "{} decisions on {} signed pages. No baseline changes.",
        queue.len(),
        checked.len()
    );
    Ok(())
}
