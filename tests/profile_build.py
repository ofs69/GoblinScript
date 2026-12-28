"""Build a timed copy of a checkout without editing the shipping sources."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess as sp

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("label", help="e.g. before or after")
parser.add_argument("--source", type=Path, default=Path("."))
parser.add_argument("--control", choices=["serial", "solo", "early", "accurate"],
                    help="reproduce intermediate benchmarks without keyframe sampling or reader preloading")
opt = parser.parse_args()
assert opt.label.isalnum()
target = Path(os.environ.get("CARGO_TARGET_DIR", "target"))
dest = target / "norm-bench/build" / opt.label
dest.mkdir(parents=True, exist_ok=True)
for name in ("src", "languages", "assets", "xtask"):
    shutil.copytree(opt.source / name, dest / name, dirs_exist_ok=True)
for name in ("build.rs", "Cargo.lock", "Cargo.toml"):
    shutil.copyfile(opt.source / name, dest / name)
toml = dest / "Cargo.toml"
toml.write_text(toml.read_text(encoding="utf8").replace('path = "vendor/ort-sys"',
                f'path = "{Path("vendor/ort-sys").resolve().as_posix()}"'), encoding="utf8")


def change(module, old, new, count=1):
    path = dest / "src" / (module + ".rs")
    code = path.read_text(encoding="utf8")
    assert code.count(old) >= count, old
    path.write_text(code.replace(old, new, count), encoding="utf8")


def mark(module, label, before):
    change(module, before, f'crate::stamp("{label}");\n    ' + before)


# Counterfactuals only in benchmark copies of the optimized tree.
if opt.control:
    change("ffmpeg", '\n        .args(["-noaccurate_seek", "-copyts"]);', ';')
    change("main", "if parallel_reads {", "if false && parallel_reads {")
    change("main", "let first = parallel_reads.then", "let first = false.then")
if opt.control == "serial":
    code = (dest / "src/exposure.rs").read_text(encoding="utf8")
    start = code.index("    let mut meds = std::thread::scope")
    end = code.index("    if meds.is_empty()", start)
    change("exposure", code[start:end], "    let mut meds = read()?;\n    prepare();\n")
elif opt.control == "solo":
    change("exposure", "if parallel_reads &&", "if false && parallel_reads &&")
elif opt.control == "early":
    code = (dest / "src/main.rs").read_text(encoding="utf8")
    start = code.index("    // Let the exposure seeks finish")
    end = code.index("    // 2. cuts --", start)
    change("main", code[start:end], "")
    change("main", "    // 1.5 exposure", code[start:end] + "    // 1.5 exposure")


change("main", "fn main() -> std::process::ExitCode {", """
fn stamp(label: &str) {
    static T: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    eprintln!("@time {} {:.6}", label, T.get_or_init(std::time::Instant::now).elapsed().as_secs_f64());
}
fn check_frames() -> bool {
    static CHECK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CHECK.get_or_init(|| std::env::var_os("GS_CHECK").is_some())
}
fn main() -> std::process::ExitCode {
    stamp("begin");""")
for label, anchor in [
    ("tools", "    // A folder stands for the videos in it"),
    ("prep", "let vrs = vr_prep(&cli, &cli.videos, &cache_root)?;"),
    ("draft", "let vr_cfg = vr_for(vrs, video);"),
    ("exposure", "let expo = if cli.no_exposure"),
    ("exposed", "let photo = expo.as_ref()"),
    ("cuts", "let cuts = match cache"),
    ("crop", "let want_crop = !cli.no_autocrop;"),
    ("probed", "let ask = cropedit::Ask {"),
    ("encode", 'live.setup("console.stage.encode"'),
    ("encoded", "let shot_edges = boundaries::shot_edges(&cuts, lat.rows"),
]:
    mark("main", label, anchor)
if "pub fn open(" in (dest / "src/boundaries.rs").read_text(encoding="utf8"):
    mark("boundaries", "cutopen", "Decoder::open(video, t.input_w")
    mark("main", "cutread", "let dec = cut_reader.unwrap_or_else(open_cuts)?;")
    mark("autocrop", "firstcrop", "let first = read_window(")
    mark("autocrop", "firstdone", "Ok(Input { dims, plain, first })")
else:
    mark("boundaries", "cutread", "let mut dec = Decoder::open(")
mark("boundaries", "infer", "let mut preds: Vec<f32> =")
mark("exposure", "sampling", "let last = n_frames.saturating_sub(1);")
sampler = (dest / "src/exposure.rs").read_text(encoding="utf8")
mark("exposure", "sampled", "return Ok(meds);" if "next.fetch_add" in sampler else "if meds.is_empty()")
change("proc", "let mut c = Command::new(tool);", """
    let mut c = Command::new(tool);
    if matches!(tool, "ffmpeg" | "ffprobe") { crate::stamp(tool); }""")
mark("ffmpeg", "selection", 'let part = dst.with_extension("part.mp4");')
mark("ffmpeg", "final", "std::fs::rename(&part, dst)")
if "fn hw_pays(" in (dest / "src/ffmpeg.rs").read_text(encoding="utf8"):
    mark("ffmpeg", "detect", "HW_BACKENDS.iter().position(|(hw, fmt)| {")
    mark("ffmpeg", "detected", "i.map(|i| &HW_BACKENDS[i])")
    mark("ffmpeg", "race", "let seek = duration_ms(src).map(")
else:
    mark("ffmpeg", "race", "let seek = (a + (b - a) * 0.1)")
    mark("ffmpeg", "cpu", "let Some(cpu) = sample(seek, None)")
    mark("ffmpeg", "device", "if let Some(card) = sample(seek, Some(backend))")
anchor = 'let mut child = cmd\n        .args(["-progress"'
change("ffmpeg", anchor, 'crate::stamp(if vf.contains("hwdownload") { "hw" } else { "sw" });\n' + anchor)
change("main", "let photo = expo.as_ref()", """
    if let Some(e) = &expo { eprintln!("@expo {} {}", e.median, e.gamma); }
    let photo = expo.as_ref()""")
# Hash the actual model inputs in the separate parity pass only.
change("boundaries", "let mut preds: Vec<f32> =", """
    if crate::check_frames() { eprintln!("@cut {}", blake3::hash(&all)); }
    let mut preds: Vec<f32> =""")
anchor = "let win: Vec<&[u8]> = frames.iter().map(|v| v.as_slice()).collect();"
change("autocrop", anchor, anchor + """
            if crate::check_frames() {
                let mut h = blake3::Hasher::new();
                for frame in &win { h.update(frame); }
                eprintln!("@window {}", h.finalize());
            }""", count=2)
change("ffmpeg", "if self.cur.as_mut().expect(\"opened above\").next_frame(buf)? {", """
        if self.cur.as_mut().expect("opened above").next_frame(buf)? {
            if crate::check_frames() {
                eprintln!("@rgb {} {}", self.index, blake3::hash(buf));
            }""")
with toml.open("a", encoding="utf8") as f:
    f.write(f'\n[[bin]]\nname = "norm-{opt.label}"\npath = "src/main.rs"\n')
sp.run(["cargo", "build", "--release", "--locked", "--bin", "norm-" + opt.label, "--manifest-path", dest / "Cargo.toml",
        "--target-dir", target], check=True)
