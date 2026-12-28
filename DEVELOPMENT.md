# GoblinScript internals

The user-facing side lives in `README.md`; everything below is for working on
GoblinScript itself. (To users, the drafts are made by real goblins; in here,
the goblin is a frozen V-JEPA 2.1 encoder and a trained head.)

The native desktop app and CLI share a frozen **V-JEPA 2.1** encoder and
the trained head in one Rust binary. Release builds embed the model.
Drafting requires **ffmpeg** and **ffprobe** on PATH with the `v360` filter
(≥ 4.2; the `winget install --id Gyan.FFmpeg` release is what's tested).
**Windows 10 (64-bit, 1903+ -- the DirectML floor) or 11**, and 8 GB of system
RAM (`bios.rs` warns below that; distinct from the ~4.5 GB VRAM working set).

Runs on any DirectX 12 GPU (NVIDIA / AMD / Intel) via DirectML. On an RTX 4090
the encoder forward is **63 ms** (`--bench`), and the encoding runs at
**~7.4x realtime** -- 4 forwards per 64-frame window on the 30 Hz grid, so the
forward alone sets an 8.5x ceiling. The stage that encoding is now half of also
carries the head, and the head has no GPU to run on: a 1024-row chunk is
**~460 ms** of CPU (the forward covers chunk + 2x ctx = 3072 rows; the envelope
decode's 3072 stepped calls are 38 ms of that). It runs on its own thread, so
that cost lands beside the encoder rather than in front of it -- see the head's
own section. Quote the stage, not the forward: the same
63 ms read as 17.7x on the 15 Hz grid, where a window was 32 frames and two
forwards, and that number outlived the grid it was measured on. The bundle is
fp16, the encoder's production dtype. A `--features cuda` build still exists and
still works, but it is no longer a fast path worth chasing: CUDA measures ~56 ms
against DirectML's 60, so the vendor-neutral backend is now at parity and the
default build is the one to ship.

That parity is recent and it came from the shape the bundle's encoder carries
attention in. Two things: attention is ONE fused `MultiHeadAttention` node
rather than a MatMul -> Softmax -> MatMul, and that node is fed a **packed**
`(B,S,N,3,H)` q/k/v tensor rather than three separate ones.
The second half is where DirectML's win is: the separate layout reaches a
generic path that still materializes the score matrix (144 ms), the packed one
reaches DirectML's native fused attention operator (59 ms). Attention went from
181 ms of a 241 ms forward to ~39 ms of a 60 ms one.

**There is no CPU fallback in a shipped bundle.** ONNX Runtime has no CPU kernel
for packed attention, so the encoder graph cannot run there at all, and `--cpu`
refuses up front (`manifest.attn`) rather than dying inside the encode stage.
That costs a real debugging tool -- the CPU provider is fp32 with no vendor EP in
the path, which is the reference a suspect draft gets bisected against when a
GPU backend MISCOMPUTES rather than fails (the fp16 overflow `encode.rs` guards
against). The replacement is a different bundle: a separate-qkv export runs
everywhere at 2.4x the DirectML cost, and its CPU forward is 4.5 s -- 74x the
shipped GPU path (peak working set 1.7 GB, down from 10 GB: ORT's CPU attention
kernel does not materialize either). `--bundle <DIR>` loads one without a
rebuild, so the reference is a bundle swap.

**VRAM did not move**: 4.5 GB on DirectML, measured before and after. The 8 GB
the README asks for is still the number.

## Pipeline

[Normalization measurements and reproduction](NORMALIZATION.md) covers
FFmpeg costs, the source matrix and the checks for identical output.

Four stages. Only the middle two involve a neural net; everything else is
plain Rust.

### Launch and command-line use

Running `goblinscript` opens the GPUI window. Dropping files on the executable
opens the same window with those videos selected. The desktop app owns
browsing, queue controls, live previews and editing.

Naming inputs in a shell runs the CLI. A terminal shows a single progress
line and the completed stages. Redirection retains the stage log. Without
a display, an empty command explains how to pass videos and `--review`
warns before drafting without the editor.

**The window's listing is one `read_dir` and nothing else** (`gui/folder.rs`).
A folder of thousands still has to feel like a text field, so everything that
would cost per-video I/O is either folded into that one pass or moved off the
window's thread: whether a video has a script beside it comes from the NAME SET
the same pass collected (not a `stat` apiece), and the ffprobe durations are a
want-list the list rewrites to the visible rows plus a lookahead -- a probe is a
process launch, and a folder's worth of them for rows nobody scrolls to is
minutes of disk the app is competing with. The filter is then a pure predicate
over the model already in memory. The drive list reads `GetLogicalDrives()`
rather than `Path::exists()` per letter, which TOUCHES each drive -- an empty
optical bay spins up and a dead network mapping waits out its timeout, on the
one screen the window opens to.

| Stage | What happens | Net |
|---|---|---|
| transcode | crop-capable height (up to 576p), 30 fps, CRF 23, x264 medium | -- |
| boundaries | TransNetV2 per-frame transition probability -> shot cuts | `transnet.onnx` |
| encode | 384x384 2-frame tubelets -> PCA latents -> int8, then the head on every 1024 rows: mask net -> attention pool -> dilated TCN -> the five heads (pos, env, ext, plat, rev) | `vjepa_pca.onnx`, then the model's `packs/<name>/mask.onnx`, `head.onnx`, `env_step.onnx` |
| styling | reversal times, level, amplitude, band snapping -> actions | -- |

**There is no model stage.** The head used to be one, reading the finished
cache back; it now runs INSIDE encode, on rows the encoder wrote seconds
earlier. `heads::Heads` takes rows through `push` and forwards each whole 1024-
row chunk on the spot -- the boundaries are still counted from row 0 and the
short tail's lookback is still decided at the end, so the chunks a streamed run
forwards are the chunks a whole-cache run would have and the tracks are
IDENTICAL (a pre-change build and this one write the same funscript byte for
byte from the same cache; that is the check to re-run on anything touching
`Heads`). What it buys is that the tracks exist while the long stage is still
running -- which is what puts the strokes on the viewport instead of a bar and
an ETA. A run that already HAS its latents streams them back off disk through
the same `Heads` (`heads::stream_cache`), so there is one path, not two.

When the head exposes `pooled`, the worker keeps its last `2 * ctx` rows
for the next full window. The standard pack needs about 7.1 MiB for that
overlap. The buffer belongs to one decode and includes cut flags, gate
mass and the spatial sums used to compute centroids. Centroid dot products
still run on the full window to preserve CPU rounding. So do the input
projection, temporal trunk and envelope. For a partial window or a graph
without `pooled`, the worker supplies the whole input. The optional
`pooled_prefix` defaults to empty, including for auto-crop.

**The head forwards on its own thread** so the encoder can keep feeding the GPU.
`Heads` is a handle over a worker that owns the two sessions;
`push` copies rows into a queue bounded in ROWS (so a cache replay pushing whole
chunks does not queue more memory than the encoder pushing windows) and returns.
One worker, FIFO, `Finish` last -- so the chunking, the ctx padding and the
envelope's history are what a single thread produced, and the byte-identity
check above is the one that proves it. Measured on a 3.5-minute clip (6 chunks):
the encode stage 37 s -> 34 s, and the GPU trace goes from ~6 idle gaps of
0.55-1.1 s inside the stage to a single unbroken 36 s of work. The one thing the
queue does change is WHEN a failure surfaces: a chunk that fails is reported at
the next `push` or at `finish`.

In a batch these do not run strictly in sequence. `normalize` is libx264 on the
CPU and the two stages after it are the GPU's, so `prefetch.rs` starts the
NEXT video's transcode the moment this one's finishes -- it runs in the
current video's GPU-bound shadow and is usually done before that video is.
One video ahead, never more, and only for videos that will actually be drafted
(normalizing one that is about to be skipped for having a script already is the
single way a head start can cost more than it saves). Measured on a 3-video
batch: 47 s -> 34 s, with byte-identical drafts. `--no-prefetch` is the
sequential baseline that number comes from.

The encode reader in `encode.rs` is bounded to one window ahead. The
normalization work does not change it. See Open for the measurements on
moving frame reads off the inference thread.

**The transcode is not an optimization.** Every clip the model has ever seen
reached it through that same re-encode. A pristine 4K source fed straight to
the encoder is off-distribution in a way nobody has measured, so GoblinScript
normalizes first and reads only from the normalized copy.

**High-fps sources draft on the normal path**: the fps filter lands every
source on the 30 fps deploy grid (a 60 fps source contributes every other
frame). Real-speed motion at that grid is the only distribution the model
has ever seen, and the only one it scripts well.

### FFmpeg work in a draft

1. The CLI and window check `ffmpeg -version` and `ffprobe -version`.
   The console uses the first response in its startup report. The CLI
   checks the bundle and GPU, resolves inputs and runs VR preflight for
   unskipped videos unless disabled. `vr::probe` reads the first picture,
   stereo and spherical side data and container duration in one JSON
   request. The queue keeps the duration even for a flat video. A missing
   duration or disabled VR check can require a separate lookup.
   Answers live under `vr/<fingerprint>.json`. A user
   can wait between preflight and drafting, so the draft probes its
   source afresh. A skipped draft does no work on its own video.
2. `ffmpeg::Source::probe` requests video dimensions, pixel format and
   **container** duration together. The same snapshot supplies the aspect
   warning, trim endpoints, progress duration and decoder surface. The
   normalized height is the greater of the bundle minimum and the crop
   height capped at the source's own height. A prefetched source gets its
   own snapshot. No process-wide information from one file decides
   whether another can decode. `Cache::open` reads size and the first and
   last MiB for the fingerprint and includes any active VR config in the
   key. A job for this source is joined, or a finished normalize reused,
   or the foreground performs the transcode.
3. Off and unknown depth use software. On tries hardware directly. Auto
   uses software for less than 30 seconds of rendered range. Otherwise,
   it seeks 10% into that range. Only the discarded samples may start
   at the preceding keyframe. Each timed decoder runs the normalization
   graph through the final pixel format. A final 2×2 view emits six bytes
   per frame for timing only. Discard eight warmup frames and time 32
   more, with one eight-second deadline across the trials. The first
   working backend needs a time below 90% of software's. If no backend
   works the software comparison is unnecessary. No sample can
   populate a cache. Failed or incomplete timing falls back to software
   if no candidate qualifies.
4. The transcode maps the first video and optional first audio. Input
   seek and duration apply the VR trim. The fps gate precedes hardware
   download. Hardware returns NV12 or P010 at source depth. Stereo
   hardware reads isolate the top or left eye before converting to
   planar 4:2:0. Software keeps the planar pin before eye extraction.
   The same CPU `v360`, bicubic scale, x264 parameters, AAC audio and
   timecode suppression apply either way. Stdout supplies progress while
   another thread drains stderr. A device failing after progress goes
   straight to software. Cancellation stops retries. Only a successful
   exit and rename make `norm<height>-<fps>-<crf>-<preset>.mp4` visible.
5. One reader makes nine independent exposure seeks into the normalized
   file. The main thread loads TransNet on a cuts cache miss. With a
   normalize and four or more logical CPUs the cut reader can fill its
   pipe during setup, and the main thread can take remaining seeks.
   Exposure uses 384×384 RGB and excludes dead rows and columns.
   Once these seeks finish, one eligible next video may normalize.
   `Prefetch::claim` matches the source path, waits for completion and
   forwards progress and errors. Dropping the queue joins the worker.
   The API runs without prefetch. TransNet reads all 48×27 RGB frames
   before the first forward and saves `cuts.json`.
6. On an autocrop cache miss, a normalized dimensions probe supplies
   both the crop and encode paths. On the same four-CPU threshold, the
   first window of the normalize can be read during session setup.
   Sparse windows every 15 seconds use independent grid-aligned seeks,
   one window ahead. The placement
   search can reopen a window with different crop filters. A cached or
   manual plan in `autocrop.json` skips this analysis. Exposure correction
   and optional softening are applied in the reading graph. A cropped
   encode reads the extra lines, while uncropped reads soften to the
   bundle height. The final RGB reader opens one pipe per distinct
   segment with the millisecond seek guard. Successful rows go from
   `latents.part` to `latents.i8` with `meta.json` for reuse. A valid
   replay feeds the heads from disk. Styling restores the trim offset.
7. Interactive work adds optional calls. The folder probes visible rows
   and lookahead, and a still uses a one-frame seek with a zero-time
   retry. Aiming decodes an eye or strip, with a dimensions lookup if
   needed. The reference renderer accepts raw BGRA on stdin.
   `proc::output_while` kills obsolete requests. Crop review and the
   desk can probe the normalize and open separate BGRA video and PCM
   audio pipes on seeks. These calls are outside unattended drafting.

### VR (`vr.rs`, `gui/aim.rs`) -- an optional stage 0

An equirectangular eye is off-distribution for the frozen encoder, so a VR
source has to become flat before it becomes latents. That needs one human
decision -- WHERE to point -- and the aiming screen collects it.

Three things carry the design:

* **The aim folds into the transcode.** `Config` supplies the eye and
  viewport filters between the fps gate and the final bicubic scale.
  One pass, no intermediate render. No flat copy
  is ever materialized, because nothing here needs one to exist afterwards.
  A static aim means v360 builds its LUT once, so the pass costs
  about what a flat transcode costs. A range trim becomes an input seek.
* **The preview IS the render.** `projector.rs` reproduces v360's mapping per
  pixel on the processor, so the screen projects the eye frames itself and
  re-aiming is a redraw, not a run of ffmpeg. **V** flips to a frame ffmpeg's
  own v360 produced: the one check that catches the preview and the renderer
  disagreeing.
* **A question never holds up the batch.** In the window, the queue looks at
  every video the moment it is added, so a clip that needs aiming says so at
  once and the others draft meanwhile. On the command line `prefetch.rs` starts
  the next video's transcode a whole draft early and cannot do that for a video
  whose aim is an open question -- so `vr_prep` asks every question up front
  and the batch then runs unattended.

The aim lands in `cache/vr/<source-fingerprint>.json` (source identity, so it
survives re-aiming), and it is folded
into the DRAFT cache key (`Cache::open`) -- re-aiming changes every pixel the
encoder sees, so it must not reuse the old aim's transcode.

**A trimmed range shifts the clock.** The draft runs on the clip's clock;
`restyle` adds `t0_ms` back at write time so the file on disk is always for the
full-length video, and the bench rebases the script by the same amount because
it plays the trimmed copy.

**The viewport aspect is the anamorphic squash.** `encode.rs` opens the decoder
at `scale=enc_res:enc_res` -- a flat squeeze into a square -- so the aspect
chosen on the screen IS the stretch the model sees. 16:9 is the shape the model
was trained at and the one every VR clip reached it in, so
`Config::aspect_warning` flags anything else; the preview looks perfectly aimed
either way, which is what makes it worth a warning.

Detection (`vr::detect`) is recall-biased and deliberately not the last word:
stereo/spherical side data decides when present, frame shape otherwise (a 2:1
frame at VR resolution is SBS, a square one is top-and-bottom). A false
positive costs one glance at a screen with a "not VR" button (**K**); a miss
costs a full-length draft of nonsense. `--vr` forces the question, `--no-vr` skips
the stage, `--vr-only` runs it without loading the model (aiming needs no GPU).

**A slow ffmpeg holds up nothing.** One frame of an 8K recording can take
seconds. The aiming screen reads on two threads (`Lanes`), one for the picture
somebody waits for and one for the film strip, which lets the first one by.
Every request has a number, and a run of ffmpeg whose number is not the newest
is killed (`proc::output_while`). No screen starts a process on the window's
own thread.

### The crop (`autocrop.rs`) and its check (`cropedit.rs`, `gui/crop.rs`)

A sparse probe runs the bundle's own mask net over short native-rate windows,
mixes the attention heads by their concentration, and reduces what is left to
one rect per shot. The rect rides the ENCODE decode chain (`SegmentedDecoder`),
never a re-encode: a re-encode was measured to land each render path on a
different clock, and the synthesized frame grid cannot drift.

**A rect is fractions of the frame, not attention cells.** The map is sampled
on the encoder's 24x24 grid and read there, but `SUBCELL`-fold bilinear
refinement between cell centres puts each row's box at 1/96 of the frame, the
edge votes are continuous percentiles, and the size, the placement search's
candidates and the picture box (letterbox bars, read per pixel LINE) all follow.
A cell is 4.2% of the frame; that used to be the step of every edge and the rung
of a six-value zoom ladder. `autocrop.py` in the training tree is the twin, and
`grid_check.py` binds them BOTH ways -- the constants by name, and a Gaussian
fixture through the whole refinement (`CROP_FIXTURE` in this file's tests).

**The check is a transport first.** A rect is judged against the action moving
under it, so the bar is a real scrub -- press and drag anywhere along it, and
the picture, the playhead and the rect follow the pointer. Arrows step a frame
(Shift a second, up and down a shot), **L** loops the shot being judged, and
**G** is the goblins' own view: the rect blown up to fill the stage, which is
what the encoder is actually handed.

**The check is asked for by default** (`--no-crop-edit`, or the tick beside the
file list, to skip it; `--crop-edit` demands it where it would be skipped). It
plays the normalized copy the crop is applied to, and it sits between the probe
and the encode, where a correction is free: nothing downstream has run yet. In
the window every video of the batch goes as far as this question before any of
them is encoded (`Engine::line`), so the questions come in one go and the long
work runs unattended after them. The price is the head start: with checks on,
most transcodes no longer hide behind an encode. A question nobody answers does
not hold the batch up either. With nothing else to do and the window untouched
for `AWAY`, the probe's own rects are used for one more video at a time, and
the video says so when it is done. Rects drawn before a check was put off are
kept in `board.json` and used in their place. A finished one can be given another crop
from the queue, which drafts it again, and one that was skipped, failed or
stopped is drafted with the check first (`Engine::check_crop`). Whatever a draft is about to be written
over goes through `keep::work` first: a file goes without a copy only when it
begins exactly as `write_styled` begins one and carries no `edits`. The
person drags a rect; what they draw replaces the vote for
that shot, or for every shot.

A hand-drawn plan is written back to `autocrop.json` marked `manual`, and
`autocrop::read_cached` then keeps it through a new checkpoint, a retuned recipe
and a different exposure -- an aim made against the picture answers to none of
them. On the command line and over the API the check is skipped when the plan came
off the cache: the answer it would ask for is already on disk. The queue asks once
for every draft instead (`JobState::settled`), and a cached plan is where the
check starts: that is how a video that was drafted before gets another crop. Left
as it is, its latents are still good. The rects ride the latent cache key
(`Plan::key`), so re-drawing one re-encodes rather than reusing the old pixels,
and the bench draws the plan it was drafted with either way.

## The window (`gui/`)

Native on both platforms, through GPUI: DirectX on Windows, Vulkan through
Wayland or X11 on Linux. There is no browser and no webview anywhere under it,
and nothing in it is served over a socket.

| File | What it holds |
|---|---|
| `mod.rs` | the window itself: the three places, settings, notices, dialogs |
| `den.rs` | the videos: folders, filter, links, what to draft and how |
| `board.rs` | the queue, and what each video needs |
| `aim.rs`, `crop.rs` | the two questions a draft can ask |
| `bench.rs`, `knobs.rs`, `desk.rs` | the editor, its table of knobs, and the state behind it |
| `engine.rs` | the batch: scout, worker, and the list on disk |
| `files.rs` | the working files: whose they are, what they take, which may go |
| `player.rs`, `still.rs` | video and sound; one frame of a video |
| `skin.rs`, `chrome.rs`, `input.rs`, `surface.rs`, `trace.rs` | the parts, the title bar, a line of text, hand-painted areas, a script drawn small |
| `demo.rs`, `stage.rs` | the 3D parts, a goblin's head and the progress bars; the scene behind the lists |
| `chief.rs`, `band.rs` | who is in the scene: the chief with his dances and gestures, and the band |

**One batch, three hands.** The SCOUT looks at each video when it is queued, so
a question that can be asked early is asked early. The WORKER drafts one video
at a time and never waits for a person. The window reads the list and changes
what is on it. The list is `board.json` in the cache root, so a batch outlives
the app: closing the window stops the draft in hand, whose cache then resumes
it. A video's cache stays until it leaves the queue, because that is what opens
it in the editor again. Removing a video can be undone, and its files go only
when that offer has passed.

**A folder in the cache belongs to a video by its fingerprint** (`files.rs`),
not by what a job remembers, so a draft that was stopped, has failed or was
aimed anew leaves nothing behind. The queue deletes only what it made itself
(`JobState::made`): a run with `--keep-cache` may have kept files for the same
video. `Settings::keep` says how much stays after a video has left the queue,
and the oldest go first. A folder outside the queue that changed within the hour
may be in the hands of another GoblinScript and is never deleted. Whoever
deletes holds `Inner::deleting` and asks once more whether the video is in the
queue; whoever starts on a video is in the queue first and then waits for that
lock. "Free up space" deletes what is large and keeps the `.json` files, because
a crop somebody drew by hand is one of them. The panel (`Root::files_card`) and
the queue show the same count, which a thread of the engine takes.

**The queue says two things: how long it takes, and whether it needs you.** Its
first line has the time left, a bar for the whole run and one button that goes
through every open question and then every new script. The time comes from the
pace of earlier drafts (`Settings::pace`) and the length of each video. A
video has one bar for its whole draft: `engine::COURSE` holds what share each
stage has, and the bar never goes back. The stage lines the console prints are
behind the info button. What can be done with one video can be done with all in
the same state. The editor ends in **Next script**, and what is drafted
meanwhile joins its line.

**One screen at a time is the other way in.** `gui::crop`, `gui::aim`,
`gui::review` and `gui::bench` put one screen up in a window of its own and
wait. That is what the command line and the API server use, so there is one
copy of every screen.

**Everything sits on one grid.** `skin.rs` holds the measures (`PAD`, `GAP`,
`BAR`, `CTL`, `ROW`, `SIDE`, `NAME`) and the parts made from them. A screen
composes those parts and names no size of its own where a measure exists.
Controls in a side panel share one left edge and one right edge, and a row of
choices is a row of equal cells. Every command is a `Cmd`, and the button, the
key and the shortcut card (**F1**) all name the same one. A list has the same
height whatever is in it, so nothing beside or below it moves.

**The parts are hardware.** Plates have the light on their upper edge and a
grain; keys stand proud and go down; what holds a value or a list is cut in.
`skin.rs` builds all of them (`plate`, `slab`, `slot`, `press`, `choice`,
`check`, `fold`), and `surface::slider` is the one fader. The palette is there
too, and a test holds every ink to a contrast on every ground it lies on.

**Keys and mouse do not get in each other's way.** **Tab** goes through the
controls of the screen, **Enter** and the space bar press the one with the ring, the arrow keys move
a fader or a choice, and **Esc** goes back to the screen's own keys. A click
works a control and never takes the keys to it. While a dialog is open the
controls behind it are not on the way.

**The editor opens with the few controls that shape a script.** Each is the
first of a group in `knobs::GROUPS`, and the finer ones of that group are in its
drawer (**F** opens all). A closed drawer has the number of the changed ones in it
beside its name, so nothing that has a say is hidden. What a preset sets is not a
change, and neither is a number that was turned back (`knobs::Kind::turn`). While
smoothing is off there is no cut speed, and the one it had comes back with it.
**Points** adds the list of points, the gauge, the playback speeds and how fast the script moves (now, and over the last
second), and **Compare** the other script. A move is marked as near the limit
from 95% of the style's speed limit on, and never where there is no limit. The
mark says how fast the move is, not that the limiter changed it.

**One switch hides the videos** (**H**, `player::cover`). Every picture out of
somebody's video is painted by `player::show`, which paints the cover in its
place, so a new screen must use it too. `player::paint` is for the pictures
that are the app's own. The scene leaves the video out of the field of a draft. The
switch is kept in `settings.json`, so the next start does not show anything
either.

**The type is IBM Plex**, Sans for words and Mono for figures, compiled in from
`assets/font` under the SIL Open Font License. The icons are Phosphor's bold
ones, MIT, each named in `skin::Icon` for what it stands for here. A state is
always an icon and a colour, and an icon that stands alone has a tooltip. The pixels are
in the logo and in the scene, where they are the point.

**The scene says what is going on**: the script under the cursor as a row of
towers one can ride along (**G**), what the models look at while they draft, or the goblin
and his mood. It is drawn on the processor into a small picture whose pixels are
blown up whole, and never beside a video that is being judged.

**The scene is one world and never starts over.** From script to script only the
towers move to their new heights. From one kind of thing to another the camera
and the goblin go on from where they are, and only once the cursor has stayed
for a moment.

**The splash is the scene with the whole window to itself.** For 2.1 s
(`SPLASH`): the letters of the first line slam down, the second line bursts out
of the floor and throws the chief up, and he lands on top (`Act::Name`; the
times are `hits`, `BURST` and `TOP`, which the fanfare in `cue.rs` is cut to).
Then the camera goes to its usual place while the name flies apart and the lists
fade in over it (`stage::alone`, `LANDS`), so there is no cut. Nothing flashes
across the whole window. The engine starts before it and nothing waits for it.
Any key or click ends it and its fanfare, and a key still does what it always
does. The music starts after it. There is none for videos dropped on the exe,
where a queue is waiting to go on, or where the system asks for less motion, and
an engine that cannot work ends it at once. Settings turns it off (**Splash**).

**Nothing waits for a drive on the window's own thread.** It may be slow, asleep
or gone, and a network that is gone takes 20 s to say so. A folder is read by a
thread; one that takes longer than a blink shows the lamps, and another can be
opened meanwhile (`Den::read`, `Den::arrive`). Tools are no quicker: yt-dlp takes
a second to say its version, so the thread that downloads asks for it. Videos are
queued while the files of removed ones are still being deleted, and the scout
waits for that (`Engine::catch_up`). When the window closes, it goes first and
its files after it (`Engine::clean_up`). The lock on a job's state is never held
over a read of the disk, because every picture takes it.

**Picks stay when another folder is opened**, and the list of them beside the
folder's own shows all (`Den::tray`, **P**). It goes folder by folder, each in the
order it is listed in, and `den::by_folder` gives the queue the same order. What
the queue has already or will skip says so there and is not counted on the button.
The list is one stop for Tab: arrows walk it, Enter goes to a video, Del takes it
off. The VR mark of a video lives as long as its pick. In a small window the folder gives up its columns
for it. While it is out, the lengths of all picks are asked for, a few at a time
and after the rows on screen. Picks that are dropped all at once, or by the
folder, can be had back for a few seconds (`Den::unpick`).

**Links are downloaded one at a time**, in the order they were pasted, each into
the folder that was open then (`den::Links`). The box takes several with space or
line breaks between them, and more can be added while one is running. One that
fails does not stop the others. yt-dlp and all it starts are one
`proc::Family`, so a cancel ends them together, and so does closing the window.

**The towers are the whole script.** Each of the 44 is an equal stretch of it.
Its height is the mean speed there against the busiest stretches of the same
script, and the colour of each lamp the speed itself, as in the editor. Single
strokes are not drawn: a script of half an hour has thousands, and a wave of
them is noise at any size the scene has. The exact line is on the card beside it.

**The corner beside the band names the track** (`sound::playing`), and so do the
settings above **Next track**. Title and artist come from `soundtrack.tsv` by the
hash of the file, and a test holds every track in `music/` to a line there.

**The band plays what is heard.** While music is on, four goblins stand in the
scene with drums, strings, a horn and keys, and only those with a part in the
score that is playing. `sound::Part` sorts the notes by General MIDI: channel 10
is the drum kit, and a program names its instrument. Each of them moves with
their own notes and with nothing else, `LAG_S` after a note is sent, because that
is when the synth lets it be heard. Between two notes nobody draws:
`sound::next_note` wakes the window. The chief dances to it. `sound::tick` cuts
every quarter note of the score into parts of about 240 ms, a pose of a dance is
one of them long, and he arrives in it with the tick. He does all seven dances
before one comes again, and sits out a set now and then. No music means no band,
which is every platform but Windows and every build without a `music/`.

**Nothing is drawn unless something moves.** The goblin watches the mouse, and
every few seconds he has a `Whim`: a blink, a wave, a run along the towers. Each
runs at the display's own rate and ends in a picture that stands still. While
only he, the band or the field of a draft moves, what stands still stays on the
graphics card. Only a patch around him and one around the band are drawn, each
when what is in it moves, over a copy of the backdrop, and a test holds them to
the pixels of the whole. A move that changes no pixel is not sent to the
graphics card, and the window is not drawn for it.
`demo::wait` is the running copper lamps for a wait that
cannot say how far it is, such as ffmpeg opening a file. Whoever asks the system for less motion, or has another window in front,
gets still pictures. The toolkit takes no shaders from an app on Windows or
Linux, which is why a picture is made on the processor at all.

With **3D animation** off, the window skips the splash and the live scene.
Videos and Queue use a close-up from the same portrait renderer as the
close dialog. The picture is cached at the size of the room under the list.
The splash preference is kept for when animation is on again.

**The scene lies under Videos and Queue, in the root of the window.** The two
screens only say what it is about (`stage::show`). They are cached views, so they
are built again when something of their own changes and not when the goblin
blinks. A screen over the scene must therefore call `cx.notify` for whatever it
shows: nothing else draws it again. What many small shapes make up in the bar,
such as the logo, is one picture, because the toolkit puts every shape of the
window in order for every frame.

**Three sounds, for events worth hearing from the next room** (`cue.rs`, which
the console uses as well): drafts are done, a video needs you, something failed.
A fourth is the sample the sound settings answer with, and a fifth the fanfare
of the splash. A button and a finished
stage make no sound. All are detuned saws under a closing filter and a drum with
a note in it, in D and in one room, synthesized when they are played. **No two
sound at once**: there is one voice, and `speak` gives it to what matters most.
A failure cuts off a question and a question cuts off "done"; what matters less
than the one that rings goes unsaid. One cue does not repeat within four
seconds, so a batch that asks three things at once asks once. While the band
plays, a cue waits for its next tick.

**The player's promise is that the picture and the clock agree.** ffmpeg decodes
onto a fixed grid and frames are shown by index. When the decoder falls behind,
the clock waits for it, and the sound waits with them. Nothing is written to
disk.

## The console

The startup report and stage log use the xterm-256 palette selected by
`--theme` (`phosphor`, `amber`, `cga` or `mono`). The window uses
`gui/skin.rs`. CLI drafts leave the terminal in its normal input mode.
Ctrl+C requests a stop at a chunk boundary and returns exit code 130.
A second interrupt exits immediately. Completed cache entries survive
either path.

`bios.rs` is the startup report, dressed as a power-on self-test. Every line is
a **real** check -- ffmpeg's version, host memory and core count, resumable
drafts in the cache, the bundle's run name, the provider chain this build will
try. The framing is invention; the diagnostics are not, because this screen is
also the first thing a user pastes into a bug report.

The report prints at once -- whoever named videos is driving a tool, not booting
a machine -- and `--quiet` skips it. Column widths are shared with the
processing log's stage lines, so a finished run reads as one printout.

`sound.rs` holds how loud the app is, and the **music**: the `music/`
playlist: every `.mid` in that folder, enumerated by `build.rs` into an
`include_bytes!` table (adding a track is dropping a file in the folder and its
title and artist in `soundtrack.tsv`), parsed
by `midly`, and played through the OS General MIDI synthesizer via `winmm`'s
`midiOutShortMsg`. The playlist is shuffled, and shuffled again once it is through,
so every track is heard before one comes back.

That path is the second design. The first rendered every score through this
file's own square-wave and LFSR-noise voices, which needed no synth and worked
everywhere -- and turned a full arrangement into an 8-bit cover. It was rejected
on hearing it. The consequence is that **music is Windows-only**; the cues
are not, and the port would be a soundfont synth behind the same `set_music`
door, with nothing outside that section changing.

The player owns its own thread. `clock` there counts time SPENT PLAYING rather
than wall time, so resuming playback starts the track exactly
where it stopped; pausing also calls `midiOutReset`, because held notes on a
hardware synth ring forever otherwise.

**Volume rides MIDI channel volume (CC 7)**, not note velocity and not
`midiOutSetVolume`. Velocity is fixed when a note starts, so a velocity-scaled
change would not be heard until the next note; `midiOutSetVolume` reaches into a
device shared with anything else using it.

`Mixer` multiplies THREE levels into each wire value: the balance the score
asked for (its own CC 7), the track's levelling gain, and the user's step. They
combine rather than override -- replacing the score's CC 7 with a master number
would flatten an arrangement's internal mix.

**They combine as AMPLITUDES, converted to a byte once at the end.** MIDI
channel volume is quadratic -- the spec defines it as `40 * log10(cc7/127)` dB,
so `amplitude = (cc7/127)^2`. Multiplying the byte therefore squares each factor
and stacks the squares: levelling a track by 0.48 and applying a 0.55 step took
a channel to **-27 dB** when about -17 dB was intended, and the music was
inaudible under a working app. `Volume::amp` is an amplitude ratio for this
reason, and `Mixer::cc7` does the single `sqrt` back to the wire. The result is
also CLAMPED, not masked: `& 0x7f` on an over-range value wraps, which would
send a channel that should be at full volume to near silence.
`no_track_is_mixed_into_inaudibility` pins every track's normal-step level into
an audible band, in dB, so this cannot come back.

**Tracks are levelled to each other.** MIDI carries no loudness, so `loudness()`
measures the score: the RMS of the energy sounding at each moment, each note
contributing its velocity scaled by its channel volume, with each note's counted
length capped (a synth's note decays whether or not the score released the key,
so a pedalled chord must not read as minutes of full-level sound). Measured raw,
the current set spans 86-230 -- about 8.5 dB, very audible when the playlist
advances. `track_gain()` divides each into `TARGET_LOUDNESS`, which is a FIXED
reference rather than the playlist's own average, so dropping in a new `.mid`
cannot re-level everything else. The clamp band is asymmetric because attenuation
is nearly free while a boost has to stay under CC 7's ceiling. The `#[ignore]`d
`report_loudness` test prints the table and is the tool for retuning the target
after adding music.

Settings controls sound, volume and the next track. Music defaults to on in
the window. For CLI drafts, use `--music`, `--volume` and `--mute`. A piped
run stays silent.

### Failures (`errlog.rs`)

**A failure has to outlive the screen it was shown on**: a console scrolls away
and a window closes. So a failure is delivered three times over:

* **The console** keeps its red line, for the run that was started from a
  terminal and still has one.
* **The queue** marks the video as failed and shows the stage it reached, the
  error and every cause under it. **Open the log** opens the file below, and
  **Try again** drafts the video again.
* **`goblinscript.log`**, beside the exe with `settings.json` and the cache.
  Appended to, one run header (version, OS, clock) plus one entry per failure,
  rotated at 512 KB into a single `.old` companion.

All three read the same `errlog::Failure` value -- what it was working on, the
stage from the live marker, and `anyhow`'s chain outermost-first -- so they
cannot say different things about one failure. The log's copy is **English
whatever the interface is speaking**: it is written to be pasted into a bug
report, and a stack of Chinese context lines is not a thing this repo can read
back. That is what `lang::en` exists for, and it is why `Live::setup`/`stage`/
`done` take a catalog KEY rather than a label -- the screen draws `lang::t(key)`
and the log remembers `lang::en(key)`, from one call, so the two can never name
different stages.

Writing is best-effort throughout, like `settings`: `record` returns the path it
wrote to and `None` when it could not (a read-only install folder), and the
report says which of those happened. A log that cannot be written never fails a
draft that otherwise worked.

**In the window a failure ends one video, never the batch.** The next video goes
on the card. A command line drafts the rest of its videos too, and then fails as
a process, with an exit message that names the log.

### Language (`lang.rs`, `languages/`)

**The words are not in the code.** `languages/<tag>.json` is one flat map of
key -> string; `t!("den.start")` reads it, `t!("key", n = 3)` fills `{n}`
placeholders. A translator opens the file, replaces the right-hand sides, and
saves it under their own tag -- no build, no toolchain, and nothing to
understand about the structure. That is the whole design goal, and it is why the
catalogs ride BESIDE the exe (`cargo xtask dist` packs the folder) rather than
inside it.

English is also `include_str!`d, as the per-key fallback. A key a translation
has not reached, a file half-finished, a typo in a key: all of them draw the
English rather than a blank or a raw key, so an incomplete translation is
partly translated instead of broken. The embedded copy stays reachable
underneath a disk `en-US.json` that replaces it, which is what keeps that
fallback true for a user's own correction of our wording -- and what `lang::en`
reads, since the failure log's English cannot be a file's to move. Catalogs are
sorted by tag with **English pinned at index 0**: that index is where `ACTIVE`
starts and where every lookup ends, so a tag that sorts ahead of `en-US`
(`de-DE`, `cs-CZ`) must not be able to take the seat the app opens in.

**A catalog loads whatever it was saved as.** The invitation is "copy the file
and edit it", so the loader meets the editors a translator actually has: a
byte-order mark (UTF-8's, or UTF-16's in either byte order -- PowerShell's `>`
writes the latter) is honoured rather than fed to `serde_json`, which fails on
it at the first character, and bytes that are still not Unicode are read lossily
so a codepage save comes out with visible replacement characters instead of no
language at all. A file that is there and does not load is NAMED at startup with
the reason -- `lang::unreadable` -- because "your language is not installed" is
the one answer that would send its author looking in the wrong place.

Selection is the palette's idiom exactly: an `AtomicUsize` index every surface
reads, `--lang` over the remembered choice over the system locale
(`GetUserDefaultLocaleName`), chosen under Settings in the window, remembered in
`settings.json`. The language is settled BEFORE clap parses, off the raw
argv, because `--help` is written in it -- and clap's own furniture (`Usage:`,
`Options:`) is not reachable from `mut_arg` and stays English.

An argument's English help is its DOC COMMENT --
`cli.*` keys only ever override it -- which is why that one family is exempt
from the catalogs-carry-the-same-keys test.

**In a console, width is display width, not `chars().count()`.** A CJK glyph is
two terminal cells, so `done_line` and `stage_body` lay out the dot leader, the
detail field and the bar's leftover width in cells, through
`console::measure_text_width`. A translated stage name then keeps the `[ OK ]`
chip in the column the startup report puts it in --
`a_translated_stage_line_puts_its_chip_in_the_same_column` and
`a_translated_live_line_stays_inside_the_terminal` cover translated output.

A style knob's `label()` is the WIRE value: `from_label` round-trips it and
`flags_line` writes it onto a command line. The bench therefore translates it
at the last moment for display only, through the `bench.preset.*` keys.

`the_source_only_asks_for_keys_the_catalog_has` is the guard that a screen
cannot name a key nobody wrote: it reads every key-shaped literal out of the
sources. Keys put together at run time are walked by the table they come from
(`gui/knobs.rs`).

The random start track uses `RandomState` (OS-seeded). The obvious clock-based
version is BROKEN on Windows and silently so: `SystemTime` has 100 ns
granularity, so `subsec_nanos()` is always a multiple of 100, and 100 is
divisible by 4 -- with four tracks `nanos % len` was always zero and the same
song played every launch. `the_launch_pick_reaches_every_track` is the test that
would have caught it; the in-range test it sat next to passed the whole time.

### GUI preview

The window requests a preview through `StageSink::watched`. The encoder
publishes the middle latent row of each window and the matching frame,
averaged onto the same grid. A cached draft supplies only the rows. The
GUI reads a snapshot from `viz::seen`. CLI and API drafts skip the worker
and frame copies. Auto-crop can still use the mask independently.

**The field is the mask net's attention** -- the ROI itself, the weighting the
trunk is about to pool each frame with. `mask.onnx` is the mask stack alone, one
latent row in and its eight sigmoid maps out, and `encode.rs` runs it on one row
per window. It is the REAL gate rather than a likeness: the mask net is a 2-D
conv stack over a single grid with no cut flag, no temporal context and no
dropout (`frontend` is deterministic by construction), so one row through this
graph computes exactly what the draft's own attention pooling used on that row.

**The heads are combined the way the pooling combines them**: each head
normalized over the grid to sum to one, then averaged. That is not a taste
choice between mean and max. Attention pooling divides each head's gate by its
own sum before it weights anything (`att = gate / gate.sum()`), so the
normalized map IS the weight that head carries and the raw sigmoid is not -- a
head sitting at 0.9 across the whole grid is loud raw and says nothing about
where the model looks. Normalized, it contributes a flat nothing and the peaked
heads show through; a test pins the contrast against what averaging the raw
sigmoids would have given. The result is one distribution over the grid,
whatever head count the checkpoint carries.

It is a separate graph for a rate reason, not an arithmetic one. `head.onnx`
already computes this gate and discards it unread, and it now runs in this same
stage -- but it runs once per 1024-row CHUNK, which is one picture per ~34 s of
video against one per window here, and it would be ~19 MB of gate to carry back
for it against 18 KB for the one row this graph is asked for.

**The cost is bounded on purpose.** One row per window is the whole control: a
window is a fraction of a rendered frame at this speed, so a single row keeps
the picture moving, and it caps the decoration at one small CPU forward per
~120 ms of wall clock. The stack is ~40 M multiply-adds (128->48 3x3, 48->32
3x3, 32->8 1x1 over 576 cells), measured at **0.43 ms on one thread** -- 0.4% of
a window -- and the session is pinned to exactly that one intra-op thread,
because everything around it is already spending the machine: the encoder owns
the GPU, and in a batch `prefetch` owns the cores with libx264. A failed or missing mask
falls back to the per-cell L2 norm of the latent row. The displayed field
and its range are smoothed separately. Switching sources reseeds both so
attention weights and band energy never blend. Preview data has no effect
on the cache or the written script.

## Styling parameters & the review loop

Every user-facing knob acts DOWNSTREAM of the head's tracks (`style::Params`):
dwell-call confidence (`--dwells`, three levels on the peak filter), the
stillness gate (`--stillness`), and pure output shaping (`--intensity`,
`--range`, `--max-speed` -- funscript-domain transforms on the finished
actions). At the defaults the surface is an identity on everything a player
could have performed anyway, and a bare run reproduces the manifest's draft
bit for bit (`default_params_are_an_identity`).

`--max-speed` is the one exception, and deliberately so: it defaults to
`MAX_POS_RATE`, the cap `jepa_infer` applies to every list IT writes, so a
transition asking for depth no device delivers is pulled in (timing never
moves). Shipping it opt-in meant every draft carried transitions the Python
decode would have clamped -- 48 per clip over the cap, peaking at 1305 pos/s,
across the out-of-sample set. `--max-speed 0` is the way back to the model's
uncapped reach; `grid_check`'s mirror set now holds the constant equal on both
sides. The manifest stays the single source of "normal"; presets override it,
they never redefine it.

The tracks stay in memory after a draft, so a parameter change re-composes and
rewrites the script in milliseconds -- the encoder never runs again. In the
window that is the **Edit** place; `--review` opens the same bench on the
drafts of one command line. On exit the console prints the equivalent flags, so
a batch re-run reproduces the accepted setting.

The bench plays the video with a gauge at the scripted position beside it,
above a scrubbable strip of the script, the whole video in one line, and the
style controls. One axis runs through all of it: every part stands at the same
moment. Every change rewrites the script on disk, so the user's own player
stays a valid second screen. The bench also shows the model's per-row
confidence head (`conf` in `head.onnx`, trained so its window mean tracks the
phase correlation the model expects against a human script): a reading at the
playhead and a band along the strip. Confidence is a property of the trunk, so
a knob never changes it and only a model switch does. A bundle exported before
the head existed has none, and the reading is left out.

**A point moved by hand moves nothing else.** It is a point of the take
(`style::Edits::points`) and the vertex it was is cut, both laid over whatever the
knobs make, so a hand edit survives a turn of one. It goes as far as the points
beside it. The API's pins are something else: they bend the script around them
toward the pin (`style::pin_actions`, see below), and takes of earlier versions
have some. While a point is dragged the strip draws it at once (`Bench::under`);
the script is made and written when it is let go. The middle button scrubs the
strip and the line of the whole video, and takes hold of no point.

**The editor opens before the other models have read the video.** They read the
latents without holding the draft (`pretrack_shared`), and take it only to shelve
what they made. Until the first look is there nothing can be changed.

**The model is a knob too.** A draft keeps the tracks it has made by (trunk,
seed): the set in hand and a shelf of the others. A trunk is a pack's head and
envelope graphs plus the manifest fields the head stage reads
(`bundle::trunk_key`), so packs that differ only in decode constants share one
and a switch between them is a restyle. A switch onto a trunk the draft does
not hold runs the head pass over the retained latents (`retrack`), under the
cuts and the crop the draft was encoded with -- the viewport belongs to the
video, so with auto-crop on a switched model can differ from that model's own
fresh draft. The queue shelves every trunk's tracks after the draft
(`pretrack`), so a switch in the editor is a restyle; the model is chosen there
or with `--model`, and `--models` (which conflicts with `--review`) writes one
script per model. `retrack_is_the_head_pass_whichever_way_it_arrives` (ignored:
it runs the bundle's head graphs) holds the switch to the head pass bit for
bit. **Compare** lays a second line under the script: another model's, the
script that was there before, a file, or a kept copy, which carries its own
model, params and actions. `desk::compose` makes the compared line first and the
script second, so the script's own model is the one left in hand.

**A passage can come from another model.** `style::Passage` is a stretch of time
and a pack name, kept in the `Edits` of a take, so undo, copies, the queue file
and the script's metadata carry it like a point set by hand. The finished action
lists are joined (`style::lay_in`), not the tracks: a decode looks at the whole
clip, so with joined tracks the script would change everywhere. Every action
outside of the passage stays as it is. At the two joins, vertices inside the
passage go until the move across is no faster than `cut_ease` or than what one of
the models does there itself. A passage being looked at travels as
`Wish::trial` and is never written.

The written funscript's `metadata` carries the author stamp, the tags, the
model and `settings` (the `flags_line` that reproduces the style, the seed
included when it is not the bundle's), plus the filler and artifact spans when
there are any. It serializes ahead of the long `actions` array so a text
editor shows it at the top of the file.

**The window never waits for a re-style.** A long video makes that
unmissable: the emission-prior fit alone is ~64 runs of the event decode over
the whole clip (`bias_fit_s` is 8000 s, so at 30 rows/s the window IS the
clip), which is 220 ms at two hours and rises from there. So a change goes to a
styler thread (`desk::Styler`) and the newest look that comes back is what is
drawn. The newest wish for a script stands for every one before it: a knob
turned while an older change is still waiting REPLACES it, because the older
answer is a script nobody will read.

The decode itself got cheaper by the same measurement: the viterbi's three
per-row `Vec`s are hoisted out of its loop (a clip-length window made that
millions of allocations per decode, and the fit runs the decode dozens of times),
and the bias fit refills one prior array instead of rebuilding it per probe.
Bit-identical output, 716 ms -> 220 ms for a two-hour fit -- see the
`#[ignore]`d `fit_cost_at_two_hours`.

### The API server (`serve.rs`)

`--serve` is the pipeline without a front end: an editor keeps its own timeline and wants the tracks
drafted once, then a styled list back in milliseconds per edit. One worker
thread runs `draft` and `retrack` one session at a time -- one GPU job at a
time -- and the request thread answers `style` itself, because `style_draft`
is the millisecond kind. The two never share a lock for long: a poll during a
re-decode answers from the status, and a style call during one answers
`409 working` rather than waiting.

A session is one video under its cache fingerprint, so a second client
asking for the same file joins the first and the cache is what makes a
restart cheap. The stage events reach the session through `StageSink`,
the one hook `Live` offers besides the console: `draft` is unchanged, and
the console run passes no sink.

The windows are the console's own. `vr_need` is the one decision of whether a
video wants aiming, and `vr_prep` (the console) and `aim` (a session) both call
it; the client's `vr: true` stands where `--vr` and the window's **This is a VR
video** stand. A session records the stage that waits for a person under `waiting`. The
workbench runs `gui::bench` on a thread of its own with one script; every
change there moves the session's params and bumps `style_rev`.

The author's pins are the one thing the API and the bench add to styling.
`style::pin_actions` runs last, after the device cap, on the source clock:
a pin replaces the model's vertices within `PIN_TOL_MS` of it and bends the
level around it toward the author's, interpolated between pins and faded
over `PIN_HORIZON_MS` past the outermost. Timing never moves. The pass is
written twice, here and in `common.pin_actions`, and `grid_check` binds
the constants and the fixture. The API is declared unstable in README.md:
a route or a field is renamed when a better shape exists, with no alias.

`probes/serve_smoke.py` in the parent tree drives every route on a
synthetic test-pattern video, and is the check to run after a change here.

## Cache

`cache/<fingerprint>/` next to the executable holds the transcode, the cuts and
the encoder's latents (~1 MB per second of video) WHILE a draft runs. The
fingerprint is a blake3 of the source's size plus its head and tail megabyte
-- deliberately not the filename. The cache is ephemeral:
a video's directory is removed the moment its funscript is written (with
`--review`, the moment the bench closes, and in the window when the video
leaves the queue -- the bench plays the normalized copy out of it -- unless the
settings say to keep it). `video.json` in it has the video's file name, for the
list of working files in the window. Its actual
job is resume-after-interrupt -- a crashed or killed draft keeps its files, and
the re-run picks up at the first missing artifact instead of paying for hours
again. `--keep-cache` keeps them after success too (a re-draft then costs
seconds), and in the window it overrules the setting; `--cache <DIR>` moves the
root.

A fully in-memory pipeline was considered and rejected: the transcode must
exist as an encoded stream (the model's input distribution includes the x264
round trip) and is read by two passes, and latents for a 6 h video are ~22 GB
-- streaming them through the head would fit, but a crash at hour two would
then restart from zero.

The latents record which bundle produced them: a new champion or a refit PCA
basis invalidates them rather than feeding a new head someone else's features.

## Building

`cargo build` is the whole of it, and `cargo test` runs green on a bare
checkout -- everything below the CLI is plain Rust with no model in it.

What a checkout does not carry is the **bundle**: the ONNX graphs and the
manifest of deploy constants that make up the goblin itself. It is a build
product of the training tree, weighing ~250 MB, so it is neither committed
nor part of the source distribution. A released `goblinscript.exe` has one
baked in.

A bundle is ONE perception and SEVERAL models. The perception -- the encoder
graph `vjepa_pca.onnx`, `transnet.onnx`, and the top-level keys of
`manifest.json` (the basis, the grid, the row clock, the transcode) -- is
what every model was trained on and what every draft encodes with once. Each
model is a **pack**, `packs/<name>/{head,mask,env_step}.onnx` plus its entry
in the manifest's `packs` map (its checkpoint, its heads and every decode
constant of its own), named for the release that first shipped it, and
`default` names the one a draft with no `--model` runs. `bundle.rs` resolves
a pack against the perception into the one flat `Manifest` every stage
reads, `Bundle::select` yields the same bundle on another pack with the
perception's bytes shared, and `build.rs` enumerates `bundle/packs/*/` into
the table the embedded build carries. That is why a second model over a
video is a head stage alone: the latents on disk are the perception's, and
every pack reads them.

```bash
cargo build --release                        # no model: needs --bundle <DIR>
cargo build --release --features embed       # bakes bundle/ into the exe
```

A release binary will hand its own bundle over: `goblinscript --dump-bundle
<DIR>` writes the baked-in graphs back out, byte for byte and named as the
manifest names them, so the directory it leaves is one `--bundle <DIR>` reads.
That is the supported way to get a model without the training tree, and it
needs no GPU and no ffmpeg -- it is bytes out of the exe, dispatched before
any of that is looked for. `--features embed` reads `bundle/` at compile time
and will not build without it.

**Two platforms, one floor each.** The session chain in `bundle.rs` is
target-gated. Windows registers DirectML, which every DirectX 12 vendor
serves, so the Windows zip runs on any card with nothing installed beyond the
driver; the `cuda` feature puts a CUDA attempt in front of it, falling back
at runtime. Linux registers CUDA, and there is nothing under it. That is a
narrower floor on purpose: the encoder's packed attention has no CPU kernel,
so a platform with no GPU provider has no floor at all, and the
vendor-neutral option -- ONNX Runtime's WebGPU provider over Dawn -- costs
2.9x (152 ms a forward against CUDA's 52 on the same 4090) because it reaches
the tensor cores from nothing but `MatMulNBits`, while asking for a second
model export and a second set of graph rewrites to feed it. So off Windows
CUDA is a dependency rather than a feature
(`[target.'cfg(not(windows))'.dependencies]`), a Linux build cannot be
configured without it, and the plain `cargo build` CI runs is the build the
release ships. The Linux binary carries `$ORIGIN` in its rpath, so the ORT
CUDA provider libraries beside it are found the way `DirectML.dll` is found
beside the exe -- and so are NVIDIA's own CUDA and cuDNN libraries when they
were dropped in there instead of installed. `cargo xtask dist` packs
whichever platform it runs on.

**One bundle, both platforms.** DirectML and CUDA each have a kernel for the
packed-QKV `MultiHeadAttention` and for Conv3d, so the same `bundle.zip`
serves Windows and Linux and there is nothing to export twice. On a 4090 the
encoder forward is 59 ms on DirectML and 52 on CUDA, and the shot-cut
detector's 100-frame window is 4 ms on CUDA against 60 on the CPU. `--bench`
runs the detector once as well as the encoder, because a GPU provider builds
a session it cannot execute and only says so at the first node.

**Why not a vendor-neutral Linux floor.** ONNX Runtime's WebGPU provider over
Dawn runs this model correctly on any Vulkan driver, and it was the Linux
floor for one release. It costs 2.9x -- 152 ms a forward against CUDA's 52 --
and the reason is not the graph: attention is 92 ms of it and the MLP 35,
both at ~32 TFLOP/s, which is ~40% of the card's *vector-ALU* fp16 peak,
because that provider reaches the tensor cores from nothing but
`MatMulNBits` while DirectML's metacommands and cuBLAS use them for
everything. The attention was already on its FlashAttention path (written
unfused it is 363 ms, and its peak allocation never holds a score matrix),
and no shape of the graph closed the gap. It also has no kernel for packed
attention or Conv3d and no 8-bit type, so it needed a second model export
with four rewrites of its own to feed it. Two artifacts and a second export
path, for a third of the speed, is what was dropped.

**The release zips come from GitHub Actions.** A `v*` tag runs
`.github/workflows/release.yml`: one runner per platform fetches the inputs
a checkout lacks from the permanent `bundle` release of this repository --
the model, `bundle.zip`, and `music.zip`, the soundtrack -- checks the model
against `bundle.sha256`, packs with
`cargo xtask dist`, and attaches the zip to the tag's release, creating a
draft when none exists. The asset names never change, so the workflow never
does; a new champion is one re-uploaded bundle zip and one new line in
`bundle.sha256`, in the commit that bumps the version. The pin is what keeps
an old tag honest: rebuilt a year later, it fails instead of embedding
whatever model is current.

The vision graphs a shipped bundle carries are **fp16**, with every Softmax
fused into `com.microsoft.MultiHeadAttention` -- a partly-fused encoder is not
a thing to ship, and `cargo xtask dist` refuses a non-fp16 bundle outright.
An fp32 encoder is twice the size and ~6.4x slower on DirectML; it exists as a
range-proof reference to attribute numerics against, never as a release.

**A build has exactly one GPU provider.** `cargo build --release --features
embed` is DirectML and `--features embed,cuda` is CUDA, and neither falls back
to the other, because the two do not live in one ONNX Runtime. `error_on_failure`
is what makes a machine without a usable card FAIL the attempt rather than
silently land on the CPU provider registered beside it, which has no kernel for
the packed attention and would die at its first node with a message about the
kernel rather than about the card. The draft is EP-independent at the product
level: the CUDA build's funscript scores the same against the reference draft
as DirectML's does.

**Which ONNX Runtime is a per-package choice, and it is about Blackwell.** The
DirectML build links the runtime the `ort` crate downloads, which is the only
one of the two that has a DirectML EP. Its CUDA provider is compiled for
sm_75, sm_80 and sm_90 with NO PTX, so it has no kernel for a Blackwell card
and nothing to JIT one from -- an RTX 50-series machine would have no GPU path
at all on Linux. So the CUDA builds link Microsoft's own
`onnxruntime-*-gpu_cuda12` package instead, which covers sm_61 to sm_120 on
Windows and sm_60 to sm_120 on Linux, and they ship it beside the binary.
`ORT_LIB_LOCATION` points at its `lib` folder; it is the variable cargo reads
and the one `xtask` packs from, so a zip cannot carry a runtime its binary was
not built against. On Linux that package holds the `.so` alone, and
`ort-sys` links a lib folder statically unless `ORT_PREFER_DYNAMIC_LINK=1`
says otherwise -- without it the build looks for `libonnxruntime.a`, finds
none, and stops with "could not link". `cargo xtask dist` sets it for the
builds it runs, so it is a bare `cargo build` that wants it in the
environment. Windows needs no such thing: its
`onnxruntime.lib` is the import library `ort-sys` asks for by name.

**The encoder runs ONE attention kernel on every card, and the choice is
ours.** ONNX Runtime picks the kernel for a `MultiHeadAttention` node per GPU,
and from compute capability 9.0 upward it prefers cuDNN's fused SDPA, demoting
flash attention to reach it. sm_120 is "9.0 and above", so an RTX 50-series
card takes that branch, and cuDNN 9.10 has no engine to build the graph with
there: `Failed to build cuDNN graph for Flash Attention`, at `node_mha0`, on
the first window of the draft. The shape is not what it refuses -- the same
path forced onto an Ada card runs the encoder at the same 60 ms -- it is
Blackwell it has nothing for. `bundle::pin_attention_kernel` sets
`ORT_ENABLE_CUDNN_FLASH_ATTENTION=0` before the first session and before the
first thread, which turns the preference off, and the runtime's own flash
attention runs instead: compiled for sm_60 through sm_120a in Microsoft's
package, and already the kernel an Ada card runs, so it is one kernel across
the whole range instead of one per GPU generation. A variable already in the
environment is left alone. `ORT_ENABLE_ATTENTION_KERNEL_DEBUG_INFO=1` makes
the runtime name the kernel it chose for each node, which is how a card's
branch is read.

Microsoft's runtime needs CUDA **12.9** beside it, not 12.6:
the older libraries load and then fail on a missing symbol, saying
`undefined symbol: cudaLibraryGetKernel` on Linux and nothing useful at all on
Windows (`Error 127`).

**The ONNX Runtime version is PAIRED to the `ort` crate, and the pairing is not
advisory.** Each `ort-sys` release names the runtime it carries bindings for --
rc.12 is 1.24, rc.13 is 1.28 -- and the crate's `api-NN` feature has to match:
`api-28` for 1.28. Running rc.12's bindings against 1.29 builds, links, draws a
numerically correct draft, and then ABORTS on Linux at teardown with `corrupted
double-linked list` (exit 134). It is silent on Windows, which is the trap: the
same mismatch is there and only one platform says so. The isolation that found
it is worth keeping: ORT 1.24.4 linked dynamically exits cleanly, so it is the
version gap and not the dynamic linking. When bumping either side, bump both,
and check the CUDA provider's architectures with `cuobjdump --list-elf` before
believing a version reaches the cards it claims to -- it carries NO PTX, so
what is not compiled in cannot be JIT'd.

`cargo xtask dist` packs `dist/goblinscript-<ver>-windows-dml.zip` (exe +
DirectML.dll + `THIRD-PARTY-NOTICES.txt` + the operator's `README.txt` -- runs
on any DX12 GPU). The version is SemVer
with a shipped-release rule: a bare `X.Y.Z` names a build the user has called
shipped, and every build ahead of that call carries a `-rc.N` suffix in
`Cargo.toml` -- so a shipped-looking dist name on disk is proof of a ship,
and a candidate can never overwrite a release. On Linux it packs
`dist/goblinscript-<ver>-linux-cuda.zip`, and on Windows
`cargo xtask dist --cuda` adds `...-windows-cuda.zip`. Whatever `bundle/`
holds is what ships -- the xtask prints its checkpoint so a stale bundle is
caught before it goes out.

**A CUDA zip carries NVIDIA's runtime.** ONNX Runtime loads its provider
library in a way that does NOT resolve that library's own dependencies from
PATH: `cudnn64_9.dll` on PATH is reported missing, and only a copy beside the
binary is found. So an installed CUDA on the user's machine buys nothing, and
the ten libraries `cargo xtask cuda-libs` names ride in the zip instead. They
come from NVIDIA's redistributable archives into `cuda-libs/`
(or `CUDA_LIBS_DIR`); the release workflow fetches them, a local pack does
not, and a missing one stops the pack by name. `CUDA_RUNTIME_WINDOWS` in
`xtask` is the list, and it is the MINIMUM measured by removing libraries
until the graphs broke -- `cudnn_engines_precompiled` is what the shot-cut
detector's Conv3d builds its engine from, while `cudnn_adv`, `cufft`, `curand`
and `nvrtc` are another 638 MB that changed no timing. NVIDIA's redistribution
terms go into that zip's notices file.

That runtime is ~1.3 GB, which is why Windows gets two zips: an NVIDIA owner
takes the CUDA one and reads 60 ms against DirectML's 72 on a 4090, one sixth
off every draft, and everyone else takes the dml zip and carries none of the
weight. On Linux there is no choice to make -- CUDA is the only GPU path, so
the one Linux zip carries it and the user needs an NVIDIA card and its driver
and nothing more.

### Licensing and third-party notices

GoblinScript is MIT (`LICENSE`). The zips carry that file and
`THIRD-PARTY-NOTICES.txt` beside the exe, and `xtask` refuses to pack without
either: MIT asks that its notice travel with every copy, and the notices file
names `LICENSE` as where the app's own terms live.

`THIRD-PARTY-NOTICES.txt` is attribution for every third-party crate and model
weight GoblinScript ships (V-JEPA 2 / TransNetV2 weights, ONNX Runtime,
DirectML, the IBM Plex and Phosphor fonts, and the Rust crate tree of both platforms). The
whole stack is permissive (MIT / Apache-2.0 / BSD / Unicode / OFL), and permissive means one obligation: reproduce
those licenses.

It is generated, not hand-edited -- the crate section comes from `cargo-about`
((`about.toml` config + `about.hbs` template, which also holds the hand-written
header for the non-crate components and the fonts' licenses). Regenerate it whenever the dependency tree
changes:

```bash
cargo install cargo-about --features cli   # once
cd goblinscript
cargo about generate --manifest-path Cargo.toml about.hbs -o THIRD-PARTY-NOTICES.txt
```

`about.toml`'s `accepted` list is the permissive set only, so a copyleft
dependency (GPL/LGPL/AGPL) entering the tree makes `cargo about` fail rather
than silently shipping a license violation -- treat that failure as "this
dependency cannot ship inside a prebuilt MIT binary," not as a config to widen.
`ffmpeg` is deliberately absent from the notices: it is invoked as an external
program the user installs, never linked or bundled, so its GPL/LGPL does not
reach the binary. Never ship an `ffmpeg` build inside the zip -- that would pull
its license in.

Without `--features embed` the binary has no model in it and needs `--bundle
<DIR>` -- which is how you iterate on a bundle without a ~250 MB rebuild each
time.

The bundle is the only seam between the research tree and the product. It is
traced from the checkpoint's own arch, every graph in it is checked against
PyTorch before it is written, and the manifest beside them carries every deploy
constant (v_std, the level-decode temperature, the stillness gate, the boundary
thresholds) so that none of them are re-guessed in Rust.

## Parity

The graphs are not trusted because they exported: a bundle is checked against
a reference forward before it ships. Two things here exist for that check and
for nothing else.

**`--from-latents`** (hidden) feeds the head stage rows read off disk instead
of an encode. It is the only way `heads.rs`'s own chunk boundaries, ctx
padding, short-tail lookback and stepped envelope buffer are the things under
test rather than a re-implementation of them, and it reaches them with the
encoder taken out of the picture. Read the result by comparing max|d| at the
chunk seams against max|d| in the interior: the two moving together is
execution-provider numerics, a seam far above the interior is the tiling.

**Determinism**, so that a comparison at the funscript level means something.
A re-draft from a kept cache is byte-identical, and a draft is EP-independent
at the product level -- so a moved number is a real change and never noise.
That level is worth checking on its own: a port that reproduces every track
and ships different actions is still a broken port, and only the actions show
it. Run one with `--no-transcode --no-autocrop --no-exposure` on a clip that
is already at the deploy spec, or the comparison measures the stages rather
than the port.

## A new model

A new model arrives as a new pack: `export_bundle.py --into <bundle>` in the
training tree traces its graphs against the bundle's own perception, verifies
each against PyTorch, and adds it beside the packs the bundle carries; a
release that moves the default names the new pack there. Drop the bundle in
and rebuild. The manifest carries the arch per pack, so a checkpoint that
only retunes the existing heads needs no Rust change. A checkpoint that adds a NEW head -- or new DECODE logic -- needs
the styler taught what to do with it: `style.rs` implements exactly the
composed styling the current champion deploys and nothing speculative —
band-rail snapping, the stillness hold, and the trapezoid-dwell
level lock with its peak call filter (`dwell_kind` + `level_lock`,
ported from jepa_infer with its numpy edge conventions). The lock's
three thresholds are per-CHECKPOINT calibration read from the manifest,
not constants: they threshold the dwell head's published posterior, so
a checkpoint whose head folds its class prior out needs its own triple
and a stale literal here would silently ship the wrong operating point
(`jepa_infer.PLAT_*` is the one definition both decoders read). The split runs
right down that line: a head is a graph and rides the export untouched, while
anything that reads its output is decode logic and lands here, as a port plus
whatever manifest constant it thresholds against.

## Open

* AMD is unvalidated locally (no AMD box); DirectML semantics are
  vendor-neutral and `--bench` self-checks finiteness and latent std in the
  field.
* **Four attention levers are measured dead -- do not re-run them.** All at the
  real shape (1x12x9216x64 fp16, a 4090), all against the full forward:
  * *Tiling the score matrix, unfused*: flat 15.0-15.3 ms per block from 2 GB
    tiles down to 16 MB, bit-identical output. Tiling does not reduce total
    traffic, because separate ONNX nodes cannot hold a tile across
    MatMul -> Softmax -> MatMul.
  * *Tiling the FUSED node*: monotonically WORSE -- 0.98x at chunk 2304 falling
    to 0.70x at 144. A smaller score buffer buys nothing and the dispatches cost.
  * *A newer DirectML*: 1.15.4 is the newest that exists (nuget
    `Microsoft.AI.DirectML`, 28 versions). There is no version to upgrade to.
  * *The WebGPU EP*, the other vendor-neutral backend: runs the graph correctly
    at 383 ms against DirectML's 144 -- 2.5x slower.

  What DID work was the input layout, which is a property of the graph and not
  of the backend: see `fuse_attention`. Two supporting measurements from the same
  session -- DirectML sustains 165-199 TFLOP/s on plain fp16 GEMM (faster than
  cuBLAS on the same card), and disabling metacommands costs 2.1x. The EP was
  never the bottleneck and the vendor kernels were always live; the graph was
  simply asking for them in the wrong shape.
* **Grouped rotary embeddings.** The packed fp16 export orders Q and K
  by even and odd channels in the projection weights and bias. A split
  reads each half contiguously. One rotation per block covers all three
  axes in fp32, using zero rotation for the last four channels. The graph
  computes the shared sine and cosine tables on the frozen grid. Folding
  those tables on the export CPU changes DirectML rounding. Keeping the
  original rank and token axis for the key mean matters on CUDA too.
  The exporter checks the packed result of every block on CPU.

  Benchmark the same bundle with both CUDA and DirectML builds. Compare
  warmed full forwards, tail latency, peak VRAM and real-clip parity.
  The node count alone cannot predict performance. DirectML can group a
  whole forward into one compiled operator. At this shape the standalone
  standard opset-23 RotaryEmbedding and the fp32 contrib operator fell
  back to CPU on DirectML, and the fp16 contrib operator changed rounding.
* **Batching alignments.** The 30 Hz grid uses four batch-one forwards
  per 64 rows. Compare speed on both providers under an 8 GB VRAM budget.
  A batch of two was slower per alignment on the 4090 than the single
  projection layout and changed quantized outputs on both providers.
* Deeper overlap than one video ahead. `prefetch.rs` hides the CPU-side
  transcode behind the previous video's GPU work, which took a 3-video batch
  from 47 s to 34 s (1.4x, drafts byte-identical). What it does NOT hide is the
  first video's transcode, or the remainder when the transcode is longer than
  the draft it hides behind -- on the synthetic clips above, 9 s of normalize
  against ~7 s of GPU leaves 2 s exposed every time. What is left is running the
  transcode at a lower preset, which is not available: the spec is corpus
  distribution, not a tuning knob.

  **Overlapping WITHIN a video is measured dead -- do not re-run it.** A frame
  reader on its own thread, one window ahead of the encoder, drafted a 3-minute
  clip at **13.3x realtime against the inline reader's 13.2x** (release build,
  same clip, byte-identical funscripts). The ~5-10% this section used to claim
  was there was never there: ffmpeg already decodes in its own process, so the
  only serial part was the pipe read, and the OS buffer covers that while the
  GPU works. A 4090 is also the most FAVOURABLE case for the idea -- the faster
  the GPU relative to the CPU, the more a read costs it -- so a wash here is a
  wash everywhere.

  That still holds at 30 Hz, where the GPU cost per frame HALVED and the
  decoder's share of the clock therefore doubled: the exact decode
  `Decoder::open` asks for (`fps=30,scale=384:384`, rgb24) standalone runs at
  **5028 fps against the 255 fps the encoder consumes**, a 20x margin. The
  decoder cannot be the limiter on any grid this encoder will run on.
* **The CPU work around the forward is ~38 ms of a 290 ms window, and it is
  memcpy, not allocation.** The encoding runs at 7.4x against the forward's 8.5x
  ceiling, and that gap is where the last in-process headroom is. What was
  reclaimed of it: the input staging buffer, the row slab and the frames are
  now allocated once per clip rather than per window (`encode.rs` -- a fresh
  frame `Vec` cost an allocation AND a 442 KB zero-fill that `read_exact`
  immediately overwrote, 64 times a window), and the viewport's mask forward
  moved to its own thread. Measured **19.14 s -> 18.80 s** on a 120 s clip,
  4 alternating reps, funscripts byte-identical: **1.8%**, and every rep
  favoured it.

  The hypothesis that this was worth ~13% was WRONG, and the accounting says
  why: a window moves **83 MB** through the CPU -- 29 MB read off the decode
  pipe and 54 MB gathered into the staging buffer -- and that gather is
  irreducible. Alignment `j` needs frames `(a, a+k)` for `a = j, j+2k, ...`,
  which are strided in the decode order and contiguous in the tensor, and ONNX
  takes no strided input. Filling per-alignment buffers as frames ARRIVE costs
  exactly the same: each frame is the head of one tubelet and the tail of
  another, so it lands in exactly 2 alignment buffers either way. The only
  reachable piece left is reading each frame straight into one of its two
  slots (1 read + 1 copy instead of 1 read + 2), worth maybe another 2% for a
  tail path that would have to pad into alignment buffers rather than frames.
