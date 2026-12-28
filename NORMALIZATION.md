# Video normalization measurements

This comparison uses the `retro-gui` code at
`1f54311141f0f1f655aea7d5a0682f067cf263d5` as the original.
The CPU was a Ryzen 7 9800X3D (8 cores, 16 logical CPUs), with 61.6 GiB
of usable RAM and an RTX 4090 (24,564 MiB, driver 617.42). The main
runs used Windows build 26300, FFmpeg 9.1 full and Rust 1.100.0. Linux
checks used Ubuntu 24.04 under WSL2, FFmpeg 6.1.1 and Rust 1.100.0
on the same machine. The two platforms use their existing inference
providers. No network, provider, pack or recipe settings changed.

## What was measured

The [draft call sequence](DEVELOPMENT.md#ffmpeg-work-in-a-draft) covers the CLI,
window, API, cache hits, optional preview calls and synchronization. The
timed runs used the unattended CLI. `tests/profile_build.py` marks a copy
of the source under the build directory. Only the instrumented copies log timing
events and hash the encoder inputs. Both builds use Cargo's locked
release profile with LTO, the same FFmpeg executable and the same bundle.

* **Preprocessing** starts at batch VR preflight and ends immediately
  before the first TransNet forward, after reading the 48×27 frames.
  It includes normalization, the device decision, exposure, TransNet
  setup and the cut reader. The batch number sums only the exposed
  waits, starting subsequent waits when the foreground begins each video.
  Concurrent work counts once. The CSV also records time until the final rename
  (`normalize`), time to the encoder stage including cuts and autocrop
  (`to_encoder`), and time from main to the first forward (`gpu_start`).
* **End to end** runs from process launch through exit after writing the
  funscript. This includes startup, tool checks, bundle and GPU setup,
  all inference and styling. Verification and optional warm replay follow
  the timer. The wall and preprocessing speedups divide matched workload
  medians. p95 uses nearest rank. At fewer than 20 samples p95 equals max.
* **Cache state** is cold at the application level. Every run creates a
  new directory. No finished normalize, cut list, crop, latent or script
  can precede its timer. `--keep-cache` retains evidence. `--resume` times
  a separate replay to a second output directory and checks unchanged
  mtimes for all five cached files, no normalize, TransNet or RGB input,
  and the same actions. Repeated reads can hit the OS page cache. No
  system-wide cache flush was attempted on this shared machine.
* **Parity** includes the entire MP4, scene cuts, crop plan, latent data
  and metadata, exposure median and gamma, and every parsed action.
  `--check` adds per-frame SHA-256 via FFmpeg, FFprobe's video frame
  timestamps, durations, count, dimensions, format and time base, and
  BLAKE3 hashes at the TransNet input, crop windows and segmented
  reader's RGB handoff. The summary checks
  outputs between modes, repetitions, builds and the corresponding clips
  in a mixed batch. Cross-OS checks use each platform's own baseline.
* **Resources** on Windows use about 100 ms samples. Process CPU seconds
  and process I/O include observed children and can miss brief processes
  or their final counters. Process transfers include pipes and cached
  reads. The separate physical disk counters cover the whole host.
  Peak RSS sums simultaneous working sets, including shared pages. WDDM
  counters track dedicated memory for the process tree, decoder running
  time and the busiest non-copy engine of the draft process. Quiet time
  sums observed intervals with zero time on those draft engines. This
  is a sampled proxy for GPU idle time, and can include setup and work
  on the CPU. Whole-device NVML utilization also includes other jobs.
  No direct memory-controller or PCIe bus counters were available.

## Test inputs

Only local synthetic fixtures were used. All 4K files are 3840×2160.
Flat 8K is 7680×4320. The SBS sources are 7680×3840, with the left eye
projected at yaw 13°, pitch −23° and horizontal FOV 90°. The small VR
case uses 431–9221 ms of 10 seconds, and the textured case uses
431–47221 ms of 48 seconds. The 1080p30 case has audio, timecode and
hard transitions. The VFR case drops one frame in five while retaining
the gaps. The dark padded case exercises non-identity exposure and crop.
A separate parity fixture, `shift`, moves a padded picture at two
cuts and has a 66 ms offset and BT.709 tags. Two longer tests copy the compressed streams into new timelines,
five passes over `long` for 600 seconds and four over `grain` for 192
seconds (431–191221 ms VR range). They measure sustained load with
repeated content. The batch order is `f30 d4 a4 vr h4`. Fixture
definitions and bitrates live in [tests/normalization.py](tests/normalization.py).

The generator uses NVENC to make the large synthetic test inputs quickly.
Only the generator uses vendor-specific encoding. The application keeps
the bundle's x264 pass. For the local default pack `v0.5.1` that means
30 fps, bicubic scale at crop-capable height 576, CRF 23, medium, GOP 60,
requested `-keyint_min 60`, scene cuts disabled and closed GOPs. The
x264 log reported an effective minimum of 31, 18 threads and three
lookahead threads on this host. All these settings were left alone. Uncropped
reads retain the 480-pixel softening step before the 384×384 encoder input.

## Where the time went

At the starting revision the CLI checked both tools at startup and ran
`ffmpeg -version` again for the non-quiet system report. Preflight probed
each eligible source. Drafting started separate processes for container
duration and dimensions. Auto could then probe depth, open a decoder to
read a single frame, probe duration again, and launch **four** FFmpeg
timings before the actual transcode. A VR trim could ask for duration
again. A flat video was probed again for aspect. Autocrop and final encode
each asked for the same normalized dimensions. Prefetch also requested
dimensions even when disabled or occupied.

The previous timing subtracted a 32-frame run from a 64-frame run on
each path. It downloaded every hardware frame and included neither the
production rate gate nor the downstream work. Device selection cached
the first success or total failure for the lifetime of the process.
Neither a failed AV1 request nor a successful 8-bit H.264 request tells
us whether the same backend can handle the next 10-bit HEVC source.

The current path shares one draft-time snapshot, reuses normalized
dimensions, and gives each source its own decision. Forced hardware
opens the transcode directly. Auto skips the comparison for effective
ranges shorter than 30 seconds. On longer inputs the device sample is
the capability test. Only a working device causes a software comparison.
Only the timing sample can start from the preceding keyframe. Its
original timestamps let FFmpeg use those frames straight away. All real
seeks still use the existing frame-accurate path.
The sample uses the actual fps, depth, eye, projection and scaling
filters and final pixel format. It omits x264, audio and muxing, which
are common to both paths. A six-byte crop at the very end counts complete
frames without sending full RGB frames through a pipe. The measured
interval covers 32 output frames after eight warmup frames per decoder.
Both the number of frames and the total eight-second deadline are
bounded. The first working device must win by more than 10%. The
threshold and margin are heuristics. The sample can mispredict on
material with substantial variation or a machine under changing load.

On a cuts miss the existing main thread prepares TransNet while
one reader makes the exposure seeks. When the main thread is available
it can take remaining seeks on normalized inputs on machines with at
least four logical CPUs. There are at most two exposure readers, one
per seek at a time. Sorting the same per-frame medians preserves the
result even when completion order changes. A cuts hit skips session
creation. Prefetch starts after exposure. The same cancellation flag,
FFmpeg exit checks, published
progress, final rename and cache keys apply.

### Limits on further changes

* Eight-frame experiments on the synthetic SBS clip changed the decoded
  frame hashes when the crop was placed **before** download on D3D11VA,
  DXVA2 or Vulkan. All eight frames differed. A Vulkan
  `libplacebo` crop with nearest sampling and dithering off also
  changed all eight frames. Cropping the downloaded NV12/P010 view before the
  planar conversion matched on all three. This halves the eye's unpack
  workload. The bus still carries a full frame for every surviving
  timestamp. For 90 7680×4320 P010 frames the unpadded payload alone is
  about 8.96 GB, calculated from three bytes per pixel. This estimate
  excludes padding, driver copies and bus overhead.
* Vulkan scaling changed hashes on both 4K AVC and 10-bit HEVC.
  `scale_d3d11` failed to configure the output surface on this system.
  Same-size planar output via `scale_d3d11` or `scale_vulkan` failed
  for the tested NV12 and P010 inputs. `v360_vulkan` rejected `hequirect`. None of those filters is enabled.
  The CPU bicubic scaler and CPU projection remain in place. Verbose
  FFmpeg logs showed an implicit conversion from P010 to planar
  10-bit 4:2:0 before scaling. Removing that conversion would let
  swscale take a different pixel path. Direct and read-only `hwmap`
  failed on D3D11VA and Vulkan. DXVA2 produced an invalid 0×0 input to
  swscale. The retained path uses `hwdownload`.
* Exact exposure samples require independent seek origins and 384×384
  RGB. The 48×27 cut frames are insufficient. Autocrop uses sparse
  windows, optional gamma and different candidate crops. The final
  segment filters depend on that result. Sharing these different
  readers would need a separate equivalence proof, buffering, or both.
  The x264 file enables seeks and interrupted-run recovery. Existing
  experiments in DEVELOPMENT.md rule out an inline encoder reader as
  a useful speedup here. No deeper speculation, re-encode, in-memory
  video cache, encoder flag change or inference change was introduced.

## FFmpeg diagnostics

Cumulative seconds, median of three processes reading the same three
seconds. Each column includes all earlier filters, decoder startup and
file close. These stages overlap and drain at different times. Small
negative differences are measurement variation. Subtracting these
columns would not give exclusive filter timings. CPU-s is the final
process's user plus kernel time. RSS is its peak in MiB.

| Input | Decoder | Decode | FPS | Download | Planar | Eye | Project | Scale | x264 | MP4 | CPU-s | RSS |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1080p60 AVC | CPU | .191 | .196 | — | .206 | — | — | .218 | .283 | .285 | 2.06 | 433 |
| 1080p60 AVC | D3D11 | .529 | .535 | .537 | .481 | — | — | .458 | .514 | .514 | 1.19 | 607 |
| 4K HEVC 10 | CPU | .610 | .610 | — | .612 | — | — | .667 | .711 | .701 | 6.06 | 1127 |
| 4K HEVC 10 | D3D11 | .647 | .634 | .691 | .689 | — | — | .700 | .752 | .763 | 2.59 | 1741 |
| 8K HEVC 10 | CPU | 2.156 | 2.194 | — | 2.303 | — | — | 2.564 | 2.523 | 2.542 | 26.92 | 3551 |
| 8K HEVC 10 | D3D11 | 1.753 | 1.777 | 1.964 | 2.178 | — | — | 2.479 | 2.506 | 2.616 | 11.62 | 5578 |
| 8K SBS 10 | CPU | 2.245 | 2.165 | — | 2.185 | 2.210 | 2.193 | 2.240 | 2.286 | 2.321 | 23.83 | 3199 |
| 8K SBS 10 | D3D11 | 1.776 | 1.764 | 1.982 | 2.092 | 2.089 | 2.140 | 2.213 | 2.279 | 2.208 | 9.17 | 4984 |

Software 8K decode alone took about 85% of the full MP4 wall time.
The 8K file run used the equivalent of 10.6 logical CPUs over its
2.54 s interval. D3D11VA saved CPU cycles, but copy, conversion and
scaling consumed the decode advantage. This is consistent with CPU and
memory traffic both mattering. There is no direct DRAM bandwidth
measurement to attribute a stall specifically to memory. On this host
the extra x264 and mux work usually overlapped a slower stage.

Median seconds for four seconds of video through x264 and file close,
three runs per backend on Windows with the original filter order.
All tested VAAPI opens failed.

| Input | Software | D3D11VA | DXVA2 | Vulkan |
|---|---:|---:|---:|---:|
| 1080p60 AVC | .328 | .584 | .648 | .897 |
| 4K60 AVC | .619 | 1.414 | 1.435 | 1.671 |
| 4K60 HEVC | .626 | .859 | .944 | 1.149 |
| 4K60 HEVC 10 | .903 | .965 | 1.115 | 1.234 |
| 4K60 AV1 10 | 1.372 | 1.394 | 1.189 | 1.364 |
| 8K60 HEVC 10 | 3.164 | 3.336 | 3.590 | 3.270 |
| 8K60 SBS 10 | 2.703 | 2.718 | 3.125 | 2.872 |

A short clip rarely repaid opening the device. Even on the synthetic
VR clip the difference over four seconds was small. The 30-second
cutoff avoids paying for two more processes on such inputs. It does
not guarantee the fastest route for every CPU or bitrate.

### Isolated changes

For a six-second D3D11VA SBS transcode, changing only the timing of
eye extraction cut median wall time from 3.735 to 3.297 s (five of
six faster, worst 3.805 to 4.025 s). Median CPU time fell from 16.85
to 10.00 CPU-s. On the textured SBS input it went from 3.807 to
3.428 s (six of six faster, worst 3.947 to 3.616 s) and from 17.59 to
10.31 CPU-s. The MP4 bytes were the same in all 24 trials.

The timing seek comparison covered four alternating pairs per decoder
and input, 64 FFmpeg processes. All delivered 40 frames without a
drop or duplicate reported by the muxer. On the textured 8K clip the
two median process times went from 1.971 + 2.479 s to 1.450 + 1.741 s.
For the 192-second timeline they went from 2.216 + 2.740 s to
1.425 + 1.748 s. Both 4K samples were close to a keyframe already.
The 120-second sample saved 0.075 s and the 600-second sample cost
0.025 s more, comparing sums of medians. These are measurements of
the selection step alone.

### CPU and format experiments

Six alternating trials per setting on Windows and six in WSL compared
the defaults with 12 software decoder threads, eight filter threads,
and both together. All 192 files matched their respective system and
fixture byte for byte. Using both settings on Windows brought flat 8K
from 4.550 to 4.270 s and peak RSS from 3552 to 2891 MiB. On textured
SBS it barely moved (5.061 to 5.026 s) and in WSL it regressed
(5.832 to 6.067 s). WSL flat 8K also slowed from 4.975 to 5.033 s.
The trials do not support a fixed thread count across CPUs and media.
The application leaves filter, decode and x264 thread selection to
FFmpeg. The encoder's thread count affects the bitstream.

Disabling CPU SIMD up to the scale step for two seconds increased
median elapsed time in three Windows runs from 0.185 to 0.242 s
on 1080p60 AVC, 0.564 to 0.681 s on 4K HEVC 10 and 1.77 to 1.99 s
on VR. A one-thread raw output encoder also distorted the sample
by limiting upstream parallelism. The sampler uses FFmpeg defaults.

### Costs isolated in the application

With hardware disabled, six alternating repetitions compared the original,
a build reusing metadata but doing exposure and setup in sequence, a
build overlapping exposure with setup, and one that also uses the main
thread for any unfinished seeks. These controls precede the separate
scene and crop read-ahead trials. Every entry is seconds.

| Input | Source work, original → shared | After normalize, original → shared | Exposure + setup, serial → overlap → with help | Warm draft, overlap → with help |
|---|---:|---:|---:|---:|
| 3 s AVC | .076 → .045 | .035 → <.001 | .787 → .489 → .443 | 1.035 → .868 |
| 1080p60 AVC | .073 → .040 | .034 → <.001 | .766 → .480 → .453 | 1.041 → .852 |
| 4K HEVC 10 | .063 → .037 | .027 → .001 | .799 → .502 → .425 | 1.040 → .877 |

“Source work” measures entry to the draft through the beginning of decoder
selection, including the cache fingerprint. The next column measures from
the start of the final rename to the beginning of exposure. FFprobe calls dropped from
seven to four per CLI draft even in off mode, including the version check.
The final removed probe was between crop and encode. Ten startup trials
put `ffmpeg -version` at 34–36 ms and the combined source probe at
36–45 ms (range of workload medians). The quiet timing runs already skipped
the optional second version check, so its saving is excluded.

Comparing the first and fourth builds, preprocessing improved in all
18 pairs by at least 0.13 s. Full draft wall time improved in 12 of
18 pairs. One 4K draft finished 1.86 s later despite the preprocessing
win. Median whole-device GPU usage during 4K preprocessing was 2% for
the original and 82% for the fourth build, even though neither was
using a hardware decoder. This is one reason to report both clocks.

### Preparing scene and crop reads

Eight alternating pairs per input compared the same metadata and
exposure changes with and without two independent FFmpeg reads during
setup. The first opens the scene decoder early and lets it fill its
existing pipe. The second prepares the first autocrop window during
encoder and head setup. The sparse sampler still uses one window ahead.
Neither change adds buffering to the encoder loop previously profiled in
DEVELOPMENT.md. The same models load on the same thread.

| Input | Remaining scene read | Crop stage | Wall | Wall wins |
|---|---:|---:|---:|---:|
| 3 s AVC | .067 → .020 | 1.490 → 1.434 | 3.825 → 3.819 | 4/8 |
| 1080p60 AVC | .091 → .044 | 1.420 → 1.395 | 4.744 → 4.714 | 7/8 |
| Dark padded 1080p | .086 → .042 | 1.897 → 1.781 | 5.112 → 4.850 | 7/8 |
| 4K HEVC 10 | .089 → .044 | 1.470 → 1.452 | 5.890 → 5.924 | 6/8 |

The remaining scene read was 38–54 ms shorter in all 32 pairs.
The wait from the start of the final rename to the first forward
improved in 31 pairs, by 51 ms at the median. The crop stage and
the full draft each improved in 24 pairs. Median paired savings were
103 ms and 145 ms, respectively. Worst paired wall loss was 595 ms
on the first short clip. Pair differences and differences of medians
can even have opposite signs, as on the 4K clip.

### When to prefetch

Starting the next normalize before exposure raised median exposed
preprocessing in the five-clip batch from 4.158 to 6.943 s. System CPU
utilization before the first forward rose from 44% to 90%, and the
first exposure and setup wait rose from 0.545 to 1.203 s. The median
estimated GPU quiet interval increased from 15.40 to 17.00 s. Total
wall time was 30.620 s (worst 32.274) at the usual start point, and
31.718 s (worst 38.955) with the earlier launch. Both runs had the
same metadata and exposure changes. The usual start won all eight
preprocessing pairs and seven wall pairs. The application still
prefetches one video ahead after exposure.

### Intermediate I/O

The transcode writes one x264 MP4. Reading that file in
1 MiB blocks and copying the file through the same loop gave these
wall times. There were five repetitions with no explicit flush to disk.
The first read can have a colder page cache than the later reads.

| Input | File MiB | Read ms, median / max | Read + write ms, median / max |
|---|---:|---:|---:|
| 1080p60 AVC | .91 | .407 / 5.505 | .820 / 1.220 |
| 4K HEVC 10 | .47 | .423 / 4.473 | .644 / .804 |
| 8K HEVC 10 | .41 | .391 / 4.516 | .741 / .798 |
| 120 s 4K | 7.09 | 2.062 / 7.789 | 3.906 / 4.089 |
| 48 s SBS | 2.51 | .972 / 7.910 | 1.732 / 1.936 |
| 600 s 4K | 35.46 | 10.528 / 12.768 | 20.512 / 22.572 |

These figures measure the cost of moving these compressed files through
the local page cache under the test conditions. Physical disk writes
can complete later. Actual analysis decodes take much longer. On this
storage, removing a seekable copy would sacrifice recovery and save
very little time.

### Linux compatibility

An intermediate version of the new source probe, per-file selector,
VR crop and exposure overlap passed the Linux release tests in WSL2
(270 ordinary tests and 12 real-FFmpeg tests). Eighteen parity runs on
`short`, `d4` and `vr` covered both builds in auto, on and off modes,
including cache replay. All matched on that platform. Both hardware
attempts in on mode fell back to software. The default VAAPI device
failed to initialize. The default render node was inaccessible, and
Vulkan lacked the required video decode queue. No driver or permission
changes were made.

The final timing-only seek and subsequent FFmpeg read scheduling were
tested on Windows.
Native Linux, a usable VAAPI device, other GPUs and slow or remote
storage remain untested.

## Reproduce the checks

Run from the GoblinScript root with the usual local bundle and runtime
libraries. The commands below use PowerShell, Python 3.11 or newer,
`blake3` and FFmpeg. The optional `--monitor` flag needs `psutil`.
Use `--software-fixtures` with both generation commands on machines
without NVENC. That changes the synthetic sources, so use the same
generated files for both builds. Use a fresh suite name for each
new comparison. All media and run logs stay under `target/norm-bench`.

```powershell
$bench = "target/norm-bench"
New-Item -ItemType Directory -Force "$bench/base" | Out-Null
git archive --format=tar --output="$bench/base.tar" 1f54311141f0f1f655aea7d5a0682f067cf263d5 src languages assets xtask build.rs Cargo.toml Cargo.lock
tar -xf "$bench/base.tar" -C "$bench/base"
cargo test --release --locked -- --quiet --test-threads=2
cargo test --release --locked -- ffmpeg::tests --ignored --test-threads=1
python -B tests/profile_build.py old --source "$bench/base"
python -B tests/profile_build.py fast
python -B tests/normalization.py generate
python -B tests/normalization.py generate --cases feature panorama
```

The final verification run stopped after ten complete pairs. All ten
matched, including the cache replays. The longer repeated comparison
of the final builds remains outstanding. To run the full parity suite
and then collect timing data separately, use the commands below.

```powershell
$cases = "short f30 f60 h4 e4 d4 d8 a4 vr vfr dark long grain batch".Split(" ")
python -B tests/normalization.py run --suite verify --cases shift --labels old fast --modes auto on off --check --resume
python -B tests/normalization.py run --suite verify --cases $cases --labels old fast --modes auto on off --check --resume
python -B tests/normalization.py run --suite fallbackcheck --cases fallback --labels old fast --modes on --check --resume
python -B tests/normalization.py run --suite verify --cases feature panorama --labels old fast --modes auto --check --resume
python -B tests/normalization.py summary --suite verify --compare fallbackcheck
python -B tests/normalization.py run --suite timed --cases $cases --labels old fast --modes auto --repeat 20 --monitor --resume
python -B tests/normalization.py summary --suite timed --compare verify
```

These commands isolate the exposure, prefetch and reader changes in
benchmark copies. The controls disable early analysis reads and use
accurate seeks for decoder timing. `serial` finishes exposure before
setup. `solo` overlaps setup with one exposure reader. `ready` starts
prefetch before exposure and `later` starts it afterward.

```powershell
python -B tests/profile_build.py serial --control serial
python -B tests/profile_build.py solo --control solo
python -B tests/profile_build.py later --control accurate
python -B tests/profile_build.py ready --control early
python -B tests/normalization.py run --suite ablate --cases short f60 d4 --labels old serial solo ready --modes off --repeat 6 --resume --monitor
python -B tests/normalization.py summary --suite ablate
python -B tests/normalization.py run --suite schedule --cases batch --labels later ready --modes auto --repeat 8 --monitor
python -B tests/normalization.py summary --suite schedule
python -B tests/normalization.py run --suite readers --cases short f60 dark d4 --labels later fast --modes off --repeat 8 --monitor
python -B tests/normalization.py summary --suite readers
```

To profile FFmpeg alone on the same fixtures, run each command
separately. Each name identifies a new local JSONL file. The GPU check
compares frame hashes without enabling any of the experimental filters
in the application.

```powershell
python -B tests/profile_ffmpeg.py --name ladder --seconds 3 --repeat 3
python -B tests/profile_ffmpeg.py --name backends --cases f60 h4 e4 d4 a4 vr d8 --hw sw d3d11va dxva2 vulkan vaapi --stages file --seconds 4 --repeat 3
python -B tests/profile_ffmpeg.py --gpu-check --hw d3d11va dxva2 vulkan --cases vr d4 h4
python -B tests/profile_ffmpeg.py --name verifythreads --cases vr grain d8 d4 --hw sw --stages file --seconds 6 --repeat 6 --decoder 0 12 --threads 0 8
python -B tests/profile_ffmpeg.py --name eyetrial --cases vr grain --hw d3d11va --stages file --seconds 6 --repeat 6 --compare-eye
python -B tests/profile_ffmpeg.py --name simd --cases f60 d4 vr --hw sw --stages scale scalar --seconds 2 --repeat 3
python -B tests/profile_ffmpeg.py --name launch --cases f60 d4 d8 --hw sw --stages startup probe --repeat 10
python -B tests/profile_ffmpeg.py --name winsample --cases grain panorama long feature --hw sw d3d11va --sample --repeat 4
```
