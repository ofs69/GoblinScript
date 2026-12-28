"""Local synthetic normalization benchmark. Run from the GoblinScript root."""
import argparse
from collections import defaultdict
import csv
import hashlib
import json
import math
import os
from pathlib import Path
from statistics import median
import subprocess as sp
import time

ROOT = Path("target/norm-bench")
# ID, size, source fps, seconds, codec, depth, Mbps. NVENC is only a
# fixture generator. The two binaries always read the same physical files.
CASES = {
    "f30": ("1920x1080", 30, 8, "h264", 8, 10),
    "f60": ("1920x1080", 60, 8, "h264", 8, 18),
    "h4": ("3840x2160", 60, 8, "h264", 8, 48),
    "e4": ("3840x2160", 60, 8, "hevc", 8, 36),
    "d4": ("3840x2160", 60, 8, "hevc", 10, 40),
    "d8": ("7680x4320", 60, 8, "hevc", 10, 100),
    "a4": ("3840x2160", 60, 8, "av1", 10, 36),
    "vr": ("7680x3840", 60, 10, "hevc", 10, 100),
    "vfr": ("1920x1080", 60, 8, "h264", 8, 16),
    "short": ("1920x1080", 60, 3, "h264", 8, 15),
    "long": ("3840x2160", 60, 120, "hevc", 10, 48),
    "dark": ("1280x720", 30, 8, "h264", 8, 6),
    "shift": ("1280x720", 30, 36, "h264", 8, 8),
    "grain": ("7680x3840", 60, 48, "hevc", 10, 180),
    "png": ("640x360", 30, 4, "png", 8, 0),
}
BATCHES = {"batch": ["f30", "d4", "a4", "vr", "h4"], "fallback": ["png", "f60", "d4"]}
EXTENDED = {"feature": ("long", 5), "panorama": ("grain", 4)}
VR_END = {"vr": 9221, "grain": 47221, "panorama": 191221}


def source(key):
    return ROOT / (key + ".mp4")


def generate(key, software):
    if source(key).is_file():
        return
    out = ROOT / (key + ".part.mp4")
    if key in EXTENDED:
        base, count = EXTENDED[key]
        generate(base, software)
        sp.run(["ffmpeg", "-v", "error", "-nostdin", "-stream_loop", str(count - 1), "-i",
                source(base), "-map", "0:v:0", "-c", "copy", "-y", out], check=True)
        return out.replace(source(key))
    size, fps, seconds, codec, depth, rate = CASES[key]
    args = ["ffmpeg", "-v", "error", "-nostdin", "-f", "lavfi", "-i",
            f"testsrc2=s={size}:r={fps}:d={seconds}"]
    if key in ("f30", "vr", "vfr"):
        args += ["-f", "lavfi", "-i", f"sine=f=430:r=48000:d={seconds}", "-c:a", "aac"]
    if key == "dark":
        args += ["-vf", "eq=brightness=-0.49,pad=1920:1080:320:180"]
    elif key == "shift":
        # A sampled window in each of three shots, on a non-zero source clock.
        args += ["-vf", "negate=enable='between(t,12,26)'[card];"
                 "color=black:s=1920x1080:r=30:d=36[bg];"
                 "[bg][card]overlay=x='if(between(t,12,26),640,0)':y=180:shortest=1",
                 "-output_ts_offset", "0.066", "-colorspace", "bt709",
                 "-color_trc", "bt709", "-color_primaries", "bt709"]
    elif key == "grain":
        args += ["-vf", "noise=alls=6:allf=t+u:all_seed=42,format=p010le"]
    elif key == "vfr":
        args += ["-vf", r"select=not(eq(mod(n\,5)\,2)),eq=brightness=-0.35", "-fps_mode", "vfr"]
    elif key == "f30":
        args += ["-vf", "negate=enable='between(t,2,5)'", "-timecode", "01:00:00:00"]
    elif depth == 10:
        args += ["-vf", "format=p010le"]
    if codec == "png":
        args += ["-c:v", "png", "-pix_fmt", "rgb24"]
    elif software:
        enc = {"h264": "libx264", "hevc": "libx265", "av1": "libsvtav1"}[codec]
        args += ["-c:v", enc, "-preset", "12" if codec == "av1" else "ultrafast",
                 "-pix_fmt", "yuv420p10le" if depth == 10 else "yuv420p",
                 "-g", str(fps * 2), "-b:v", f"{rate}M"]
    else:
        args += ["-c:v", codec + "_nvenc", "-preset", "p4", "-g", str(fps * 2), "-b:v", f"{rate}M"]
    args += ["-y", out]
    print("generating", key, flush=True)
    sp.run(args, check=True)
    out.replace(source(key))


def cache_id(key):
    # Share the generated ID with WSL, which reads the same fixture files.
    try:
        import blake3
    except ImportError:
        stamp = json.loads((ROOT / (key + ".id")).read_text())
        assert stamp["size"] == source(key).stat().st_size
        return stamp["id"]
    path = source(key)
    size = path.stat().st_size
    h = blake3.blake3(size.to_bytes(8, "little"))
    with path.open("rb") as f:
        h.update(f.read(1 << 20))
        if size > 2 << 20:
            f.seek(-(1 << 20), 2)
            h.update(f.read())
    return h.hexdigest()[:16]


def aim(folder, key):
    vr = folder / "vr"
    vr.mkdir(exist_ok=True)
    (vr / (cache_id(key) + ".json")).write_text(json.dumps(dict(
        layout="sbs", projection="hequirect", ih_fov=180, h_fov=90,
        out_w=1920, out_h=1080, aim=dict(yaw=13, pitch=-23), touched=True,
        range_ms=[431, VR_END[key]])))


def digest(data):
    return hashlib.sha256(data).hexdigest()


def file_hash(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def verify(folder, key, check):
    cache = next(folder.glob(cache_id(key) + "*"))
    norm = next(cache.glob("norm*.mp4"))
    actions = json.loads((folder / (key + ".funscript")).read_bytes())["actions"]
    results = {file: file_hash(cache / file)
               for file in ("cuts.json", "autocrop.json", "meta.json", "latents.i8")}
    results.update(actions=digest(json.dumps(actions, sort_keys=True).encode()), n=len(actions),
                   mp4=file_hash(norm), bytes=norm.stat().st_size)
    if check:
        frames = sp.check_output(["ffmpeg", "-v", "error", "-nostdin", "-i", norm,
                                  "-map", "0:v:0", "-fps_mode", "passthrough", "-f", "framehash", "-"])
        pts = sp.check_output(["ffprobe", "-v", "error", "-select_streams", "v:0",
                               "-show_entries", "stream=width,height,pix_fmt,time_base,nb_frames:"
                               "frame=pts,duration", "-of", "json", norm])
        results.update(frames=digest(frames), clock=digest(pts))
    return results


def draft(label, key, mode, opt, rep):
    cases = BATCHES.get(key, [key])
    folder = ROOT / opt.suite / f"{key}-{mode}-{label}-{rep}"
    folder.mkdir(parents=True)
    for k in cases:
        if k in VR_END:
            aim(folder, k)
    target = Path(os.environ.get("CARGO_TARGET_DIR", "target"))
    exe = target / "release" / ("norm-" + label + (".exe" if os.name == "nt" else ""))
    args = [exe, "--bundle", "bundle", "--cache", folder, "--keep-cache", "--out", folder,
            "--no-crop-edit", "--mute", "--quiet", "--hwaccel", mode]
    if opt.serial:
        args += ["--no-prefetch"]
    env = os.environ.copy()
    env.pop("GS_CHECK", None)
    if opt.check:
        env["GS_CHECK"] = "1"
    monitor = None
    if opt.monitor:
        from profile_resources import Monitor
        monitor = Monitor()
    t = time.perf_counter()
    with sp.Popen(args + [source(k) for k in cases], stdin=sp.DEVNULL,
                  stdout=sp.PIPE, stderr=sp.PIPE, env=env) as p:
        if monitor:
            monitor.start(p.pid)
        stdout, stderr = p.communicate()
        wall = time.perf_counter() - t
    samples = monitor.stop() if monitor else []
    if p.returncode:
        print(stdout.decode(errors="replace")[-900:], stderr.decode(errors="replace")[-900:])
        raise RuntimeError(f"draft failed for {key}")
    lines = stderr.decode(errors="replace").splitlines()
    events = [(l.split()[1], float(l.split()[2])) for l in lines if l.startswith("@time ")]
    times = dict(reversed(events))
    attempts = [(name, t) for name, t in events if name in ("sw", "hw") and t < times["final"]]
    row = dict(label=label, key=key, mode=mode, rep=rep, wall=wall, events=events,
               expo=[l for l in lines if l.startswith("@expo ")],
               samples=samples, outputs={k: verify(folder, k, opt.check) for k in cases})
    if monitor:
        row.update(monitor.disk)
    if opt.check:
        rgb = [l for l in lines if l.startswith("@rgb ")]
        assert rgb
        row.update(rgb=digest("\n".join(rgb).encode()), rgb_frames=len(rgb))
        for marker in ("cut", "window"):
            hashes = [l for l in lines if l.startswith("@" + marker + " ")]
            assert hashes, f"missing {marker} inputs"
            row[marker] = digest("\n".join(hashes).encode())
    if opt.resume:
        # A separate output folder avoids the skip rule. Keep the warm
        # cache run out of the cold preprocessing and wall metrics.
        out = folder / "replay"
        out.mkdir()
        args[args.index("--out") + 1] = out
        files = [f for k in cases for f in next(folder.glob(cache_id(k) + "*")).iterdir()
                 if f.name in ("cuts.json", "autocrop.json", "latents.i8", "meta.json") or f.suffix == ".mp4"]
        assert len(files) == 5 * len(cases)
        stamp = [f.stat().st_mtime_ns for f in files]
        t = time.perf_counter()
        warm = sp.run(args + [source(k) for k in cases], stdin=sp.DEVNULL,
                      capture_output=True, check=True, env=env)
        row["replay"] = time.perf_counter() - t
        assert stamp == [f.stat().st_mtime_ns for f in files]
        for marker in (b"@time selection", b"@time infer", b"@rgb "):
            assert marker not in warm.stderr
        for k in cases:
            file = k + ".funscript"
            assert json.loads((folder / file).read_bytes())["actions"] == json.loads((out / file).read_bytes())["actions"]
    if attempts:
        backend, started = attempts[-1]
        first = attempts[0][1]
        sampled = max((t for name, t in events if name == "sampled" and t <= times["exposed"]),
                      default=times["exposed"])
        row.update(pre=times["infer"] - times["prep"], selection=started - times["selection"],
                   transcode=times["final"] - started, backend=backend, retries=len(attempts) - 1,
                   exposure=sampled - times.get("sampling", times["exposure"]),
                   cutread=times["infer"] - times["cutread"], cuts=times["crop"] - times["cuts"],
                   crop=times["encode"] - times["crop"], encode=times["encoded"] - times["encode"],
                   to_encoder=times["encode"] - times["prep"], gpu_start=times["infer"])
        row.update(preflight=times["draft"] - times["prep"], source=times["selection"] - times["draft"],
                   normalize=times["final"] - times["prep"],
                   detection=times.get("detected", 0) - times.get("detect", 0),
                   trial=first - times.get("race", first),
                   ffmpeg=sum(name == "ffmpeg" for name, _ in events),
                   ffprobe=sum(name == "ffprobe" for name, _ in events))
        # With one-file lookahead, only the part still blocking each video
        # counts. The first interval includes the batch-wide VR preflight.
        start = times["prep"]
        waits = []
        for event, when in events:
            if event == "draft" and waits:
                start = when
            elif event == "infer":
                waits.append(when - start)
        assert len(waits) == len(cases)
        row["pre"] = sum(waits)
        # A software-only first clip must not poison later hardware offers.
        if key == "fallback" and mode == "on":
            groups = []
            for name, _ in events:
                if name == "selection":
                    groups.append([])
                if name in ("sw", "hw"):
                    groups[-1].append(name)
            print("attempts", label, groups, flush=True)
            if not any(name == "detect" for name, _ in events):
                assert len(groups) == len(cases) and all("hw" in g for g in groups)
    else:
        raise RuntimeError("expected an uncached normalize")
    print(label, key, mode, rep, backend, "pre", round(row["pre"], 3),
          "wall", round(wall, 3), flush=True)
    with (ROOT / opt.suite / "runs.jsonl").open("a") as out:
        print(json.dumps(row), file=out)


def resources(samples):
    if not samples:
        return {}
    stats = dict(cpu_s=samples[-1][1], peak_rss_mib=max(s[2] for s in samples),
                 read_mib=samples[-1][3], write_mib=samples[-1][4],
                 system_cpu_pct=median(s[9] for s in samples))
    if all(s[5] is not None for s in samples):
        stats.update(system_gpu_pct=median(s[5] for s in samples))
    if all(len(s) == 13 for s in samples):
        stats.update(peak_vram_mib=max(s[12] for s in samples),
                     decoder_s=sum(s[11] for s in samples) * 1e-7,
                     gpu_busy_s=sum(s[10] for s in samples) * 1e-7,
                     gpu_quiet_s=sum(b[0] - a[0] for a, b in zip(samples, samples[1:]) if b[10] == 0))
    return stats


def measures(row):
    values = resources(row["samples"])
    if values:
        before = [s for s in row["samples"] if 0 < s[0] < row["gpu_start"]]
        if before:
            values.update(pre_system_cpu_pct=median(s[9] for s in before))
            if "system_gpu_pct" in values:
                values.update(pre_system_gpu_pct=median(s[5] for s in before))
        values["logical_cores"] = values["cpu_s"] / row["wall"]
        if "gpu_busy_s" in values:
            values["draft_engine_pct"] = 100 * values["gpu_busy_s"] / row["wall"]
    values["normalized_mib"] = sum(o["bytes"] for o in row["outputs"].values()) / 2**20
    if row["key"] in BATCHES:
        starts = [t for e, t in row["events"] if e == "draft"]
        finishes = [t for e, t in row["events"] if e == "final"]
        assert len(starts) == len(finishes) == len(BATCHES[row["key"]])
        values["later_normalize_wait"] = sum(max(0, b - a) for a, b in zip(starts[1:], finishes[1:]))
    return values


def summary(suite, compare):
    rows = defaultdict(list)
    parity = {}
    for folder in [*compare, suite]:
        with (ROOT / folder / "runs.jsonl").open() as f:
            for r in map(json.loads, f):
                key = r["key"]
                if folder == suite:
                    r.update(measures(r))
                    rows[key, r["mode"], r["label"]].append(r)
                fields = {(key, k): r[k] for k in ("expo", "cut", "window", "rgb", "rgb_frames") if k in r}
                for case, values in r["outputs"].items():
                    fields.update({(case, k): v for k, v in values.items()})
                for field, value in fields.items():
                    if parity.setdefault(field, value) != value:
                        raise ValueError(f"{folder} {key} {r['label']} {r['mode']} rep {r['rep']} differs in {field}")
    print("workload mode build count, seconds (median / nearest-rank p95 / max)")
    table = []
    for group, runs in sorted(rows.items()):
        print(*group, len(runs), end=" ")
        row = dict(zip(("case", "mode", "build"), group), count=len(runs))
        names = ["pre", "wall", "gpu_start", "ffmpeg", "ffprobe", "replay", *measures(runs[0])]
        names += ["system_read_mib", "system_write_mib"]
        if group[0] not in BATCHES:
            names += ["preflight", "source", "selection", "detection", "trial", "transcode", "normalize",
                      "exposure", "cutread", "cuts", "crop", "to_encoder", "encode"]
            row["hw_count"] = sum(r["backend"] == "hw" for r in runs)
        for name in names:
            if not all(name in r for r in runs):
                continue
            xs = sorted(r[name] for r in runs)
            stats = median(xs), xs[math.ceil(.95*len(xs))-1], max(xs)
            row.update({name + "_" + k: round(v, 4) for k, v in zip(("median", "p95", "max"), stats)})
            if name in ("pre", "wall", "replay"):
                print(name, "/".join(f"{n:.3f}" for n in stats), end=" ")
        table.append(row)
        print()
    with (ROOT / suite / "summary.csv").open("w", newline="") as out:
        writer = csv.DictWriter(out, list(dict.fromkeys(k for row in table for k in row)))
        writer.writeheader()
        writer.writerows(table)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["generate", "run", "summary"])
    parser.add_argument("--labels", nargs="+", default=["before", "after"])
    parser.add_argument("--modes", nargs="+", default=["auto"], choices=["auto", "on", "off"])
    parser.add_argument("--suite", default="compare")
    parser.add_argument("--compare", nargs="+", default=[], help="check parity with other local suites")
    parser.add_argument("--repeat", type=int, default=1)
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--resume", action="store_true", help="separately check a warm cache replay")
    parser.add_argument("--monitor", action="store_true", help="sample psutil, NVML and WDDM on Windows")
    parser.add_argument("--software-fixtures", action="store_true", help="generate new fixtures with CPU encoders")
    parser.add_argument("--serial", action="store_true")
    parser.add_argument("--cases", nargs="+", choices=[*CASES, *BATCHES, *EXTENDED], default=list(CASES))
    opt = parser.parse_args()
    ROOT.mkdir(parents=True, exist_ok=True)
    assert all(v.replace("-", "").isalnum() for v in [opt.suite, *opt.labels, *opt.compare])
    if opt.command == "summary":
        return summary(opt.suite, opt.compare)
    if opt.command == "generate":
        for key in opt.cases:
            if key not in BATCHES:
                generate(key, opt.software_fixtures)
                stamp = {"id": cache_id(key), "size": source(key).stat().st_size}
                (ROOT / (key + ".id")).write_text(json.dumps(stamp))
        return
    for rep in range(opt.repeat):
        for i, key in enumerate(opt.cases):
            for mode in opt.modes:
                for label in opt.labels[::1 if (rep + i) % 2 == 0 else -1]:
                    draft(label, key, mode, opt, rep)


if __name__ == "__main__":
    main()
