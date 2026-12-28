"""Cumulative FFmpeg costs for fixtures from normalization.py, independent of ONNX."""
import argparse
import hashlib
import json
import re
import subprocess as sp
import time

from normalization import CASES, EXTENDED, ROOT, VR_END, source

BACKENDS = {"d3d11va": "d3d11", "dxva2": "dxva2_vld", "vaapi": "vaapi", "vulkan": "vulkan"}
CROP = "crop=iw/2:ih:0:0"
VR = "v360=input=hequirect:output=flat:h_fov=90:v_fov=58.716:w=1024:h=576:yaw=13.0000:pitch=-23.0000:roll=0"
PIN = "format=yuv420p|yuv420p10le"
SCALE = "scale=-2:576:flags=bicubic"
X264 = "-c:v libx264 -crf 23 -preset medium -pix_fmt yuv420p -g 60 -keyint_min 60 -x264-params scenecut=0:open-gop=0".split()


def filters(key, hw):
    surface = "p010le" if CASES[key][4] == 10 else "nv12"
    stages = {"decode": "", "gate": "fps=30"}
    if hw != "sw":
        stages["download"] = "hwdownload,format=" + surface
    stages["planar"] = PIN
    if key in ("vr", "grain"):
        stages.update(crop=CROP, project=VR)
    stages["scale"] = SCALE + ",format=yuv420p"
    stages["x264"] = stages["file"] = ""
    return stages


def command(key, hw, stage, duration, decoder=0, threads=0, early=False):
    if stage == "startup":
        return ["ffmpeg", "-version"]
    if stage == "probe":
        return ["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
                "stream=width,height,pix_fmt:format=duration", "-of", "json", source(key)]
    args = ["ffmpeg", "-hide_banner", "-nostdin", "-nostats", "-benchmark", "-y"]
    if stage == "scalar":
        args += ["-cpuflags", "0"]
        stage = "scale"
    if key in ("vr", "grain"):
        args += ["-ss", "0.431"]
    if hw != "sw":
        args += ["-hwaccel", hw, "-hwaccel_output_format", BACKENDS[hw]]
    if threads:
        args += ["-filter_threads", str(threads)]
    if decoder:
        args += ["-threads:v", str(decoder)]
    args += ["-t", str(duration), "-i", source(key), "-map", "0:v:0"]
    vf = []
    for name, expr in filters(key, hw).items():
        if expr:
            vf.append(expr)
        if name == stage:
            break
    if vf:
        if early and hw != "sw" and CROP in vf:
            vf.remove(CROP)
            vf.insert(vf.index(PIN), CROP)
        args += ["-vf", ",".join(vf)]
    if stage in ("x264", "file"):
        args += X264
    if stage == "file":
        return args + ["-write_tmcd", "0", ROOT / "profile.mp4"]
    return args + ["-f", "null", "-"]


def measure(args):
    t = time.perf_counter()
    p = sp.run(args, stdout=sp.DEVNULL, stderr=sp.PIPE)
    wall = time.perf_counter() - t
    text = p.stderr.decode(errors="replace")
    stats = dict(re.findall(r"bench:.*?(\w+)=([0-9.]+)", text))
    cpu = re.search(r"utime=([\d.]+)s stime=([\d.]+)s", text)
    return dict(ok=p.returncode == 0, wall=round(wall, 4), rss_kib=int(stats.get("maxrss", 0)),
                cpu=round(sum(map(float, cpu.groups())), 4) if cpu else None)


def sample(key, hw, keyframe):
    """Time the decision only. The output is discarded even on success."""
    base, count = EXTENDED.get(key, (key, 1))
    a, b = (.431, VR_END[key] / 1000) if key in VR_END else (0, CASES[base][2] * count)
    graph = command(base, hw, "scale", 1, early=True)[-4] + ",crop=2:2:0:0"
    args = ["ffmpeg", "-v", "error", "-nostdin", "-ss", f"{a + .1 * (b - a):.3f}"]
    if keyframe:
        args += ["-noaccurate_seek", "-copyts"]
    if hw != "sw":
        args += ["-hwaccel", hw, "-hwaccel_output_format", BACKENDS[hw]]
    args += ["-i", source(key), "-map", "0:v:0", "-frames:v", "40", "-vf", graph,
             "-progress", "pipe:2", "-f", "rawvideo", "-flush_packets", "1", "-"]
    t = time.perf_counter()
    with sp.Popen(args, stdout=sp.PIPE, stderr=sp.PIPE) as p:
        first = p.stdout.read(6 * 8)
        start = time.perf_counter()
        frames = p.stdout.read(6 * 32)
        end = time.perf_counter()
        _, report = p.communicate(timeout=30)
    stats = dict(line.split(b"=", 1) for line in report.splitlines() if b"=" in line)
    ok = (p.returncode == 0 and len(first) == 48 and len(frames) == 192 and
          stats.get(b"dup_frames") == stats.get(b"drop_frames") == b"0")
    return dict(ok=ok, wall=round(time.perf_counter() - t, 4), first=round(start - t, 4),
                span=round(end - start, 4), keyframe=keyframe)


def compare_gpu(key, hw):
    """Unshipped experiments only. Compare frame hashes before x264."""
    cmd = command(key, hw, "scale", 1)[:-3]
    vf = cmd.pop()
    tests = {"reference": vf}
    for mode in ("read", "read+direct"):
        tests["hwmap_" + mode] = vf.replace("hwdownload", "hwmap=mode=" + mode)
    if hw != "dxva2":
        scaler = "d3d11" if hw == "d3d11va" else hw
        surface, planar = ("p010le", "yuv420p10le") if CASES[key][4] == 10 else ("nv12", "yuv420p")
        tests["device_planar"] = vf.replace(
            "hwdownload,format=" + surface,
            f"scale_{scaler}=format={planar},hwdownload,format={planar}")
    if CROP in vf:
        eye = vf.replace(CROP + ",", "").replace("hwdownload", CROP + ",hwdownload")
        tests["device_crop"] = eye
        tests["host_view"] = vf.replace(PIN + "," + CROP, CROP + "," + PIN)
        if hw == "vulkan":
            proj = VR.replace("v360=", "v360_vulkan=")
            tests["device_vr"] = eye.replace(VR + ",", "").replace("hwdownload", proj + ",hwdownload")
            view = ("libplacebo=w=iw/2:h=ih:crop_w=iw/2:crop_h=ih:crop_x=0:crop_y=0:"
                    "upscaler=nearest:downscaler=nearest:dithering=none:apply_filmgrain=0:"
                    "apply_dolbyvision=0:format=" + surface)
            tests["device_blit"] = eye.replace(CROP, view)
    elif hw != "dxva2":
        tests["device_scale"] = vf.replace(SCALE + ",", "").replace(
            "hwdownload", f"scale_{scaler}=1024:576,hwdownload")
    reference = None
    for label, graph in tests.items():
        p = sp.run(cmd + [graph, "-frames:v", "8", "-f", "framehash", "-"], capture_output=True)
        frames = [l.rsplit(b",", 1) for l in p.stdout.splitlines() if not l.startswith(b"#")]
        if p.returncode or len(frames) != 8:
            print(key, hw, label, "failed")
        elif label == "reference":
            reference = frames
            print(key, hw, label, hashlib.sha256(p.stdout).hexdigest())
        elif reference is not None:
            changed = sum(a[-1] != b[-1] for a, b in zip(frames, reference))
            print(key, hw, label, "changed", changed, "exact", frames == reference)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cases", nargs="+", choices=[*CASES, *EXTENDED], default=["f60", "d4", "d8", "vr"])
    parser.add_argument("--hw", nargs="+", choices=["sw", *BACKENDS], default=["sw", "d3d11va"])
    parser.add_argument("--seconds", type=float, default=4)
    parser.add_argument("--repeat", type=int, default=3)
    parser.add_argument("--stages", nargs="+", help="cumulative stages or startup, probe, scalar (scale without SIMD)")
    parser.add_argument("--decoder", nargs="+", type=int, default=[0])
    parser.add_argument("--threads", nargs="+", type=int, default=[0])
    parser.add_argument("--compare-eye", action="store_true", help="alternate the two hardware crop orders")
    parser.add_argument("--sample", action="store_true", help="compare accurate and keyframe seeks for timing samples")
    parser.add_argument("--gpu-check", action="store_true", help="compare experimental device filters on eight frames")
    parser.add_argument("--name", default="ladder")
    opt = parser.parse_args()
    if not opt.sample and any(k in EXTENDED for k in opt.cases):
        parser.error("extended fixtures require --sample")
    if opt.gpu_check:
        for key in opt.cases:
            for hw in opt.hw:
                if hw != "sw":
                    compare_gpu(key, hw)
        return
    assert opt.name.isalnum()
    with (ROOT / (opt.name + ".jsonl")).open("x") as out:
        for i in range(opt.repeat):
            for key in opt.cases:
                for hw in opt.hw[::1 if i % 2 == 0 else -1]:
                    if opt.sample:
                        for quick in [False, True][::1 if i % 2 == 0 else -1]:
                            row = sample(key, hw, quick)
                            row.update(key=key, hw=hw, rep=i)
                            print(json.dumps(row), file=out, flush=True)
                            print(key, hw, quick, row["wall"] if row["ok"] else "failed", flush=True)
                        continue
                    for dec in opt.decoder[::1 if i % 2 == 0 else -1]:
                        for threads in opt.threads[::1 if i % 2 == 0 else -1]:
                            for stage in opt.stages or filters(key, hw):
                                assert stage in filters(key, hw) or stage in ("startup", "probe", "scalar")
                                orders = [False, True] if opt.compare_eye else [False]
                                for early in orders[::1 if i % 2 == 0 else -1]:
                                    row = measure(command(key, hw, stage, opt.seconds, dec, threads, early))
                                    row.update(rep=i, key=key, hw=hw, stage=stage, decoder=dec, threads=threads, early=early)
                                    if stage == "file" and row["ok"]:
                                        row["sha256"] = hashlib.sha256((ROOT / "profile.mp4").read_bytes()).hexdigest()
                                    print(json.dumps(row), file=out, flush=True)
                                    print(key, hw, stage, dec, threads, row["wall"] if row["ok"] else "failed", flush=True)


if __name__ == "__main__":
    main()
