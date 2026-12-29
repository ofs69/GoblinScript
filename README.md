# GoblinScript

Drop in a video, get a funscript. **Made by real goblins.**

A goblin watches the video and scrawls a matching script: strokes where the
action is, timed to the motion on screen. The result lands next to the video
as `video.funscript`, ready for any player that reads funscripts. Treat it as
a solid first draft -- the goblin aims to nail the rhythm and the timing, and
you can fine-tune anything else in your favorite editor.

> **This repository is the inference client only.**
>
> It is the app that *runs* a trained model -- decode, perception, and the
> styling that turns what the goblins see into strokes. It is **not** the
> training pipeline, and it does **not** contain the models themselves. They
> are a separate ~250 MB bundle -- one perception and every model a release
> carries -- baked into released binaries; a build from source needs one
> passed with `--bundle`.
>
> The training pipeline is
> [GoblinTrainingGrounds](https://github.com/ofs69/GoblinTrainingGrounds).
> It trains a model on your own video/funscript pairs, compares it with the
> released one, and exports it as a pack this app loads.

## Using it

Start `goblinscript` and its window opens. Tick the videos you want scripts
for, or drop them on the window, and press **Draft**. The queue shows how far
each one is, and **Edit** plays a finished draft with its script under it.
Close the window whenever you like: the queue is where you left it next time.

Any key or click skips the splash, and **Settings** turns it off.
Turn off **3D animation** in **Settings** for a still goblin under Videos
and Queue. This also skips the splash and stops rides along a script.
Video playback and editing still work as usual.

### Command line

Pass files, a folder or a URL to draft from a shell. The CLI reports progress
on one line and prints a summary for each stage. Redirect output to keep a
plain log. Ctrl+C stops a draft and keeps completed work for the next run.

Use `--review` to open the GUI editor after drafting. For an unattended batch
of flat videos, `--no-vr --no-crop-edit` skips the interactive checks.
Run `goblinscript --help` for all options.

```
goblinscript video.mp4                  the script appears next to the video
goblinscript D:\clips                   every video in that folder
goblinscript video.mp4 --out D:\scripts put the scripts somewhere else
goblinscript video.mp4 --model v0.4.0  draft with another of the models it carries
goblinscript video.mp4 --models v0.5.1,v0.3.0
                                        both, from one look at the video:
                                        video.funscript and video.v0.3.0.funscript
```

### Models and editing

Open **Model** in Videos or Edit. The check marks the current model. Click
a name to change it, or click a star to choose the default for the next
launch. A star leaves the current selection and queued drafts alone. Click
the filled star again to return to the bundle default on startup.

The queue shows the speed of the current stage in multiples of real time.
At 4×, one second of work covers four seconds of video. A finished draft
shows the overall speed across stages, excluding time spent waiting for
your input.

A release carries several models, each named for the release that first
shipped it, and every one of them watches the video the same way -- so a
second model costs seconds, not a second encode. `--model` picks one, and
`--models` writes them side by side. The editor holds the video as every model
reads it, so another model rewrites the script at once. Under **Compare** you
lay a second line under the script: another model's, the script that was there
before, any funscript you open, or a copy you kept with **Keep a copy**.
**Switch to it** (or **X**) swaps the two while the video plays, and the
playhead stays where it is. If the other model is better at one place only,
**Use here** (or **U**) takes that passage from it and leaves the rest of the
script alone: drag the two ends, look at it, then **Apply**. Every script records the model and the settings
that wrote it.

**H**, or the eye at the top of the window, hides the pictures of your videos on
every screen until you press it again. Everything goes on working behind it.

**Crop** opens on every detected shot. Drag the rectangle to move it or a
corner to resize it. **Aim** starts a VR video with one view. Drag the picture
or click the panorama to aim. Direction, roll and zoom apply to the selected
shot. The lens, projection, eye layout and trim apply to the whole video.

On either screen, seek and press **C** to split. Both shots start with the
same framing. **Delete** joins the selected shot to the previous one and
keeps the earlier framing. **Ctrl+Z** undoes a change. **Up** and **Down**
move between shots. Split lands on a hard cut (Aim) or a faint mark (Crop)
within a quarter second.
For an exact split, step a frame first with **Left** or **Right** in Crop,
or **,** or **.** in Aim.

Every boundary in Crop tells the generator about a cut. Joining a detected
cut leaves a faint mark where you can split to bring it back. In Aim a split
only adds a cut when the view changes. Join those changes in Aim.

In a batch, the queue finds each crop first so you can review them together.
**Decide later** keeps unfinished work. After five minutes away the queue
can continue with a waiting crop as you left it. Clear **Let me check each
crop** or pass `--no-crop-edit` to skip review. On a finished video, **Change
the crop** and **Change the view** let you revise the framing. **Cancel**
leaves the draft alone. A new VR render starts with fresh crops. Returning
to the same render restores its crops while its working files are available.

GoblinScript only replaces an existing script when you ask. If you edited
it by hand, a copy stays beside it with a `.funscript.bak` extension. Remove
the `.bak` suffix to restore it. The new draft keeps your style settings.
The video file itself is never touched.

English and Chinese ship with the app. Translations in `languages/*.json`
appear under **Settings**.

A draft needs working files, about 4 GB for an hour of video. They stay while
the video is in the queue, so that its script opens at once, and are deleted
with its place there. **Settings**, **Working files** shows what they take, for
each video, and deletes what you do not want to keep; there you can also have
some of them kept after a video has left the queue. **Free up space** in the
queue deletes those of one video and keeps its script.

In **Videos**, tick a folder or press **Space** on it to pick all videos
directly inside it. Subfolders are skipped. Click the folder icon or name
or press **Enter** to open it. A dash in the box means some of its videos
are picked. Tick it to pick the rest, or clear a checked box to unpick that
folder's videos. **Picked** lists your choices across folders.

Right-click a video or a folder to open it in Explorer or copy its path,
and a video also to play it in your own player.

Everything works with the mouse, and **F1** lists the keys. `goblinscript
--help` lists every option of the command line, which needs no display.

### Serving an editor

`goblinscript --serve` runs the goblins as a sidecar for another program: a
funscript editor that draws the draft under its own timeline and re-styles it
every time the author moves a point. It binds to localhost, prints one JSON
line with the `port` and the access `token`, then answers requests until its
standard input closes or a client posts `/quit`. Every drafting option on that
command line (`--cache`, `--no-autocrop`, `--dwells` ...) is what each session
drafts under.

**The API is unstable.** Routes, fields and units change whenever a better
shape exists, without an alias or a version bump; the client that ships beside
a build is the one that fits it. Every request carries the token in an
`x-goblin-token` header. `API.md` is the reference: every route, every
field, the windows, and a client in twenty lines.

| Route | What it does |
|---|---|
| `GET /health` | the build, the model, the session count |
| `GET /manifest` | the deploy constants, the default params, the preset ladders |
| `POST /sessions` `{video, vr?, crop_edit?}` | open (or join) the session for a video and draft it |
| `GET /sessions/ID` | the stage in flight, a person waited on, the stages done, or the clip's clock once ready |
| `GET /sessions/ID/tracks?from_ms&to_ms` | the per-row tracks on the video clock |
| `POST /sessions/ID/style` `{params..., pins?, from_ms?, to_ms?}` | the styled actions, milliseconds |
| `POST /sessions/ID/workbench` | open the editor on this session |
| `DELETE /sessions/ID` | forget the session (its cache stays) |
| `POST /quit` | exit |

The decisions a person makes keep the windows the app opens for them. Before
the encode, the VR view and the crop: a session that reaches one reads
`working` with the stage's key under `waiting`, its window opens, and the draft
continues when the person is done there. `vr` is absent to detect, `true` to
ask for the view whatever the detector thinks (and to aim again a video that
has an aim), `false` to draft the raw frames, or a sidecar object to apply as
it is. `crop_edit` is absent to ask when the crop was just probed, `true` to
ask always, `false` never.

After the draft, the **workbench**: the editor in a window of its own, with the
video, the simulator and every styling knob. Open it as often as you like. The
knobs settled there are the session's style from then on -- every style call
starts from them, the status carries them under `params` and `flags`, and
`style_rev` counts the changes so a client knows to ask again.

A style call takes every styling knob as a field, every one optional
and falling back to the session's style, plus `pins`: `[[ms, pos], ...]`
vertices the author placed. A pin replaces the model's vertices within 60 ms
of it and bends the level around it toward the author's; the model's other
reversal times stay where they were. A seed that moved is head-stage work:
the call answers `409 redecoding` and the session reads `working` until the
tracks are back.

## What you need

* **Windows 10 (64-bit) or 11**, or **Linux** on x86-64 with glibc 2.38 or
  newer (Ubuntu 24.04, Fedora 39, Debian 13, Arch, or the like).
* A graphics card with **8 GB of VRAM**: any **DirectX 12** card on Windows
  (NVIDIA, AMD, Intel), or an **NVIDIA** card on Linux with its display
  driver, version 525 or newer. There is no CPU-only mode: the goblins think
  in a form only a GPU can hold.
* The package for your card. `windows-dml` runs on every DirectX 12 card and
  is the small download. `windows-cuda` and `linux-cuda` want an NVIDIA card,
  and they carry NVIDIA's CUDA 12 and cuDNN 9 libraries with them, so CUDA is
  nothing you install.
* **8 GB of system memory**, or more.
* [ffmpeg](https://ffmpeg.org/) on your PATH -- `winget install --id Gyan.FFmpeg`
  and then a new terminal on Windows, `sudo apt install ffmpeg` on Linux.
* Keep every file from the zip in one folder with the goblinscript binary.
  The libraries are found there, and nowhere else.

Roughly half the video's running time on a fast GPU. Everything runs on your
machine: no uploads, no internet needed.

Funscripts drive adult toys, and adult video is what the goblins were taught
on. Nothing here is for anyone under 18.

## Building it

```
cargo build --locked --release    # use a separate bundle
cargo test --locked --workspace   # includes the release packager
```

The model is not in this repository, but a **released** `goblinscript.exe`
hands its own over. Ask it for one, and point your build at what it writes:

```
goblinscript --dump-bundle bundle             # from a release exe, into ./bundle
cargo run --release -- --bundle bundle        # open the GUI
cargo run --release -- --bundle bundle VIDEO  # draft from a shell
```

Those are the same bytes the release drafts with, so your build now drafts
identically. To bake them in instead -- your own standalone exe, or a whole
release zip beside `LICENSE` and the third-party notices:

```
cargo build --release --features embed     # reads ./bundle at compile time
cargo xtask dist                           # -> dist/goblinscript-VER-windows-dml.zip on Windows,
                                           #    dist/goblinscript-VER-linux-cuda.zip on Linux
```

A Windows build fetches its ONNX Runtime through cargo and needs nothing set.
A Linux build links Microsoft's `onnxruntime-linux-x64-gpu_cuda12` package,
the one that reaches every NVIDIA card: unpack it, point `ORT_LIB_LOCATION` at
its `lib` folder and set `ORT_PREFER_DYNAMIC_LINK=1`. It also wants
`libasound2-dev`, `libfontconfig-dev`, `libxkbcommon-dev`,
`libxkbcommon-x11-dev` and `pkg-config` from the distribution. The crate tree
is cargo's to fetch on both.

A CUDA zip carries NVIDIA's CUDA 12 and cuDNN 9 libraries beside the binary,
which the pack reads from `cuda-libs/` (or `CUDA_LIBS_DIR`) and never
downloads for you. That is every Linux zip, and the Windows zip that
`cargo xtask dist --cuda` adds. `cargo xtask cuda-libs` prints the exact
names to put there, out of NVIDIA's redistributable archives at
<https://developer.download.nvidia.com/compute/>.

`music/` is empty in a checkout and the app runs silent; any General MIDI
`.mid` files dropped in there become the playlist.

The release zips are built by GitHub Actions from a version tag. The inputs a
checkout lacks sit on the permanent `bundle` release of this repository:
`bundle.zip`, the perception and every model both platforms run, and
`music.zip`. `bundle.sha256` pins the bundle a version embeds, and the
workflow refuses any other.

### Optional integration checks

The default test suite works without a model bundle. Run these additional
checks one at a time with the tools and data listed below.

```
# FFmpeg and FFprobe on PATH, using generated inputs
cargo test --locked --bin goblinscript -- --ignored --test-threads=1 ffmpeg::tests::
# Local bundle with two different model trunks, using synthetic latents
cargo test --locked --bin goblinscript -- --ignored retrack_tests::
# yt-dlp on PATH, using a local loopback server
cargo test --locked --bin goblinscript -- --ignored dl::tests::
```

The remaining opt-in checks measure performance, exercise audio playback
or compare stored tracks. See [DEVELOPMENT.md](DEVELOPMENT.md) for the
pipeline and measurement details.

## License

MIT -- see `LICENSE`. Third-party components (ONNX Runtime, DirectML, the model
weights, the Rust crate tree) are attributed in `THIRD-PARTY-NOTICES.txt`.
