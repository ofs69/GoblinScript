"""Main window, mixed-language layouts, startup, settings, storage and shell."""
from spec import ALL, DEFAULT, MINIMUM, MOTION, STRESS, case


def root(name, fixture, *steps, screen="root", **kw):
    case(screen + "." + name, fixture, *steps, **kw)


def boot(name, fixture, *sequence, **kw):
    root(name, fixture, *sequence, screen="startup", **kw)


boot("first", "small", "hover:cover den.rows=6 queue.n=0", start="den.focus=true root.splash=false root.probe_waiting=false aligned.videos=true", rows=ALL)
case("startup.watch", "small", "hover:scene:.1:.8 gaze~", "hover:scene:.9:.8 gaze~", "wait:200 place=den",
     rows=MOTION)
boot("args", "launch.splash", "key:s queue.n=1 queue.phases.0=Checking", start="root.splash=false root.probe_waiting=false den.picked=1", rows=MOTION)
boot("restore", "restore.splash", "click:hold queue.held=false", "worker:checked queue.phases.0=Waiting",
     "worker:begin queue.phases.0=Working", "worker:complete queue.phases.0=Ready",
     start="root.splash=false root.probe_waiting=false queue.held=true queue.phases.0=Checking queue.phases.1=Checking queue.phases.2=Failed queue.phases.3=Ready",
     why="Restored interrupted items wait for explicit resume. Keep failures and completed drafts.")
boot("restore-preferences", "reopen", "resize:1280x720 width=1280 height=720", "key:h cover=true", "click:menu",
     "click:lang-1 lang=zh-CN", "click:zoom-2 want=1.25", "click:audio-2 audio=Silent", "key:escape",
     "key:ctrl-q closed=true saved=true", "reopen place=den width=1280 height=720 lang=zh-CN want=1.25 cover=true audio=Silent",
     "key:h cover=false", why="Reopen the saved viewport, language, zoom, audio and privacy cover after a normal exit.")
boot("restore-queue", "reopen", "click:pick-1 den.picked=1", "key:s place=board queue.phases.0=Checking",
     "worker:checked queue.phases.0=Waiting", "worker:begin queue.phases.0=Working",
     "key:ctrl-q root.leaving=true", "click:leave closed=true saved=true",
     "reopen place=board queue.held=true queue.phases.0=Checking queue.n=1", "click:hold queue.held=false",
     "worker:checked queue.phases.0=Waiting", "worker:begin queue.phases.0=Working", "worker:complete queue.phases.0=Ready",
     why="Restore one interrupted draft from the queue ledger, hold it, resume and finish it exactly once.")
boot("cli-mute", "muted.musical", "click:menu", "click:volume-0 volume=quiet settings.music=true settings.muted=false",
     "key:escape", "key:ctrl-q closed=true saved=true", start="audio=Silent")
boot("cli-quiet", "quiet.musical", "click:menu", "click:volume-2 volume=loud settings.music=true settings.muted=false",
     "click:audio-2 audio=Silent settings.muted=true", start="audio=Cues")
boot("loading", "waking", "worker:awake queue.up=true den.rows=6", start="queue.up=false queue.sick=false")
boot("folder", "slow", "wait:3050 den.busy=true den.rows=0", "wait:951 den.busy=false den.rows=6", start="den.busy=true")
boot("retry", "sick", "click:rouse queue.sick=false queue.up=false", "worker:awake queue.up=true", start="queue.sick=true")
boot("splash", "splash", "wait:350 root.splash=true", "wait:950 root.splash=true", "wait:805 root.landing=true root.splash=false",
     "wait:175 root.landing=true", "wait:176 root.landing=false root.probe_waiting=true place=den", start="root.splash=true root.probe_waiting=true", rows=MOTION)
boot("skip", "splash", "click:splash root.splash=false root.landing=true root.probe_waiting=false", "wait:351 root.landing=false", rows=MOTION)
boot("type", "splash", "key:f3 root.splash=false root.probe_waiting=false place=board", "wait:360 root.landing=false", rows=MOTION)
boot("reduced", "splash.covered", "key:h cover=false persisted=false", start="motion=false root.splash=false root.probe_waiting=false cover=true")
boot("bad-engine", "sick.splash", "click:rouse root.splash=false root.probe_waiting=false queue.sick=false", rows=MOTION)
root("tabs", "ready", "click:den place=den", "click:board place=board", "click:bench place=bench",
     "click:den place=den", "key:ctrl-tab place=board", "key:ctrl-tab place=bench", "key:ctrl-tab place=den")
root("no-drafts", "small", "click:bench place=den root.toast^", "wait:5900 root.toast^", "wait:101 root.toast=null")
root("cover", "bench", "click:cover cover=true persisted=true", "key:space bench.play=true", "wait:300 bench.frame>",
     "key:h cover=false persisted=false", rows=STRESS)
for fixture in ("crop", "aim", "ready", "small"):
    root("privacy." + fixture, fixture + ".covered", "hold:h cover=true", "click:cover cover=false persisted=false",
         start="cover=true")
root("repeats", "small", "hold:f3 place=den", "hold:h cover=false", "hold:down den.at=1")
root("resize", "small.long", "resize:960x640 width=960 height=640", "resize:1280x720 width=1280 height=720",
     "resize:1920x1080 width=1920 height=1080", "resize:1440x900 width=1440 height=900")
root("ceiling", "small", "key:ctrl-=:6 want=3 zoom=1.5", "key:ctrl-= want=3",
     "key:ctrl--:7 want=1 zoom=1", "key:ctrl-- want=1")
root("focus", "small", "key:tab focus~ den.focus=false", "key:tab focus~", "key:shift-tab focus~",
     "key:escape den.focus=true focus=0", "key:shift-tab focus~", "key:enter root.menu=true",
     "key:escape den.focus=true")
root("focus-key", "small", "key:tab den.focus=false", "key:space den.folder=null den.rows=1", "click:0 den.focus=true den.folder=Demo",
     rows=("desk",))
root("escape", "small", "click:menu root.menu=true", "click:menu:.02:.01 root.menu=true",
     "click:behind:.05:.5 root.menu=false den.focus=true")
root("translate", "small", "click:menu", "click:lang-1 lang=zh-CN settings.lang=zh-CN", "click:lang-0 lang=en-US settings.lang=en-US",
     "key:escape den.focus=true")
root("sound", "small", "click:menu", "click:audio-0 audio=Full settings.music=true", "wait:200 track#2", "click:track calls@track",
     "key:escape", "hover:playing", "click:menu", "click:audio-2 audio=Silent settings.muted=true track=null", "click:audio-1 audio=Cues settings.muted=false")
root("credit", "small", "click:menu", "click:audio-0 audio=Full", "wait:200 named=true", "click:animation-1 poster=true",
     "key:escape poster=true named=true", "click:board place=board poster=true named=true", "click:menu", "click:audio-1 named=false",
     "click:animation-0 poster=false", "click:audio-0", "key:escape", "wait:200 named=true")
root("loudness", "small", "key:ctrl-,", "click:volume-0 volume=quiet settings.volume=quiet",
     "click:volume-2 volume=loud settings.volume=loud", "click:volume-1 volume=normal settings.volume=normal")
root("opening", "small", "key:ctrl-,", "click:opening-0 opening=true", "click:opening-1 opening=false")
root("animation", "reopen.splash", "key:ctrl-, root.menu=true", "key:tab:6", "key:right settings.animation=false",
     "key:escape stage=false poster=true", "key:ctrl-q closed=true saved=true",
     "reopen place=den opening=true root.splash=false settings.animation=false stage=false poster=true",
     "hover:scene:.1:.8 gaze% stage=false", "wait:2400 stage=false poster=true gaze%",
     start="settings.animation=true stage=true poster=false", rows=MOTION + ("min", "linux-min"))
root("animation.ride", "ready", "click:ride ride=true", "click:menu", "click:animation-1 settings.animation=false ride=false",
     "key:escape stage=false poster=true", "key:g ride=false stage=false", "click:scene:.3:.91 ride=false stage=false",
     "wait:900 stage=false poster=true gaze%", "click:menu", "click:animation-0 settings.animation=true stage=true poster=false",
     "key:escape", "wait:400", "click:ride ride=true", rows=MOTION)
root("zoom", "small", "click:menu", *(f"click:zoom-{i} want={v}" for i, v in enumerate([1, 1.25, 1.5, 1.75, 2], 1)),
     "click:zoom-0 want=null")
root("menu-focus", "small", "key:ctrl-, root.focus=true", "key:tab focus~", "key:right lang=zh-CN", "key:left lang=en-US",
     "key:tab focus~", "key:right audio=Silent", "key:left audio=Cues",
     "key:escape den.focus=true")
root("settings", "small.long", "click:menu root.menu=true aligned.settings=true", "click:keys root.help=true root.menu=false",
     "click:shut root.help=false den.focus=true", rows=ALL)
root("help-outside", "small", "key:f1", "click:help:.02:.1 root.help=true", "key:f3 root.help=true place=den",
     "click:help-behind:.01:.5 root.help=false den.focus=true")
for fixture, key in zip(("bench", "crop", "aim", "mixed"), ("enter", "?", "escape", "f1")):
    root("help." + fixture, fixture, "key:f1 root.help=true", "wheel:help root.help=true", f"key:{key} root.help=false",
         rows=STRESS if fixture == "bench" else DEFAULT)
for action in ("click:stay", "key:escape", "key:enter"):
    root("stay." + action.split(":")[1], "busy", "key:ctrl-q root.leaving=true", action + " root.leaving=false board.focus=true queue.n=4")
root("quit-tab", "busy", "key:ctrl-q root.leaving=true", "key:tab focus~", "key:enter root.leaving=false board.focus=true")
root("quit", "busy", "key:ctrl-q root.leaving=true", "click:leave closed=true saved=true")
root("finish", "jobs", "worker:begin", "key:ctrl-q root.leaving=true", "worker:complete queue.phases.0=Ready",
     "key:escape root.leaving=false")
root("quit-editor", "bench", "key:p bench.pins#1", "key:ctrl-q closed=true saved=true")


def files(name, *steps, fixture="solo.storage", **kw):
    root(name, fixture, "click:menu", "click:files root.files=true root.focus=true", *steps, screen="files", **kw)


files("empty", "click:shut root.files=false den.focus=true", fixture="small")
files("close", "click:files-card:.02:.02 root.files=true", "key:f2 place=board root.files=true",
      "click:files-behind:.05:.4 root.files=false board.focus=true")
files("folder", "click:folder calls@open", "key:escape root.files=false board.focus=true")
files("retention", *(f"click:keep-{i} queue.keep={k} settings.keep={k}"
                     for i, k in [(1, "Upto(25)"), (2, "Upto(50)"), (3, "Upto(100)"), (4, "Everything"), (0, "Nothing")]))
files("forced", "key:escape queue.keep=Everything", fixture="storage.kept")
files("breakdown", *(f"click:@root.files.{k}:.25 root.expanded={k.title()} aligned.storage=true" for k in ["queue", "broken", "done", "recent"]),
      "click:@root.files.recent:.25 root.expanded=null", rows=STRESS)
files("scroll", "click:@root.files.broken:.2", "wheel:lots:.5:.5:-400 root.expanded=Broken",
      "wheel:lots:.5:.5:400 root.expanded=Broken", fixture="storage.lots")
files("switch", "click:go-1 root.confirm=true queue.cache#4", "click:@root.files.done:.25 root.confirm=false queue.cache#4")
for category, group, item in [("broken", 1, 3), ("done", 2, 2)]:
    for mode in ("group", "one"):
        button = f"go-{group}" + (f"-{item:016x}" if mode == "one" else "")
        files(f"{category}.{mode}", f"click:@root.files.{category}:.25", f"click:{button} root.confirm=true queue.cache#4",
              f"click:{button} root.confirm=false", "wait:100 root.going=false root.stuck=0 queue.cache#3 queue.cache@lot-1 queue.cache@lot-4",
              why=f"Only the confirmed {category} lot leaves this isolated cache. Retain active and recent items.")
files("release", "click:@root.files.queue:.25", "click:go-0-0000000000000001 root.confirm=true",
      "click:go-0-0000000000000001 root.confirm=false", "wait:100 queue.ready.0=false queue.cache#3", fixture="ready.storage")
files("tooltip", "click:@root.files.broken:.2", "hover:name-1-0000000000000003", "wait:900 tooltip^")
case("files.scroll.card", "storage.lots", "click:menu root.menu=true", "click:files root.files=true",
     "click:@root.files.broken:.2 root.expanded=Broken",
     "wheel:files-card:.02:.5:-400 root.expanded=Broken root.files=true",
     "wheel:files-card:.02:.5:400 root.expanded=Broken root.files=true",
     "click:shut root.files=false den.focus=true",
     rows=MINIMUM,
     why="Scroll outside the inner list, retain its category and close by pointer.")

for mode, kind, event in [("cli", "bench", "key:pagedown bench.idx=1"), ("api", "bench", "key:p bench.pins#1 calls@moved"),
                          ("cli", "crop", "key:d crop.hand=true"), ("cli", "aim", "key:pagedown aim.idx=1")]:
    response = {"cli.bench": "accepted-2", "api.bench": "returned", "cli.aim": "clips-2",
                "cli.crop": "edited"}[mode + "." + kind]
    cancel = "keep" if kind == "crop" else response
    case(f"windows.{mode}.{kind}", f"standalone.{kind}.{mode}", "click:cover cover=true", "key:h cover=false", event,
         f"key:enter closed=true calls@answer calls@{response}", entry=f"{mode.upper()} {kind} Shell", rows=DEFAULT)
    case(f"windows.{mode}.{kind}.escape", f"standalone.{kind}.{mode}", f"key:escape closed=true calls@answer calls@{cancel}",
         entry=f"{mode.upper()} {kind} Shell")

# GPUI's platform close hook runs on TestWindow, independent of OS hit testing.
PLATFORM = ("portable", "linux")
root("close-idle", "small", "request-close closed=true saved=true", rows=PLATFORM)
root("close-active", "busy", "request-close root.leaving=true queue.n=4", "click:stay root.leaving=false",
     "request-close root.leaving=true", "request-close closed=true saved=true", rows=PLATFORM)
for kind, answer in [("aim", "clips-2"), ("crop", "keep"), ("bench", "accepted-2")]:
    case("windows.close." + kind, "standalone." + kind + ".cli", f"request-close closed=true calls@answer calls@{answer}",
         rows=PLATFORM)
for fixture in ("small", "mixed", "bench", "crop", "aim"):
    case("root.reader." + fixture, fixture, "reader a11y.count>0 a11y.named_controls>0",
         rows=PLATFORM,
         why="GPUI exposes the screen and at least one explicitly named interactive control to a connected reader.")

# OS-owned behavior is explicitly outstanding even if the GPUI hover frame exists.
for name in ("minimise", "maximise", "close", "grip"):
    gesture = ["press:grip", "drag:grip:.53", "release:grip:.53"] if name == "grip" else ["click:" + name]
    case("windows.chrome." + name, "small", "hover:" + name + " place=den", *gesture, "native:" + name + " native=true",
         why=f"The window manager should complete the {name} action.", rows=DEFAULT)
case("windows.chrome.shell", "standalone.crop", "hover:close", "click:close", "native:close-shell closed=true",
     rows=DEFAULT)
case("windows.chrome.context", "small", "right:grip", "native:window-menu native=true")
case("windows.chrome.double", "small", "double:grip", "native:toggle-maximize native=true")
case("windows.chrome.restore", "small", "native:restore native=true")
for edge in ("top", "bottom", "left", "right", "top-left", "bottom-left", "top-right", "bottom-right"):
    x = ".001" if "left" in edge else ".999" if "right" in edge else ".5"
    y = ".001" if "top" in edge else ".999" if "bottom" in edge else ".5"
    case("windows.edge." + edge, "small", f"hover:root:{x}:{y}", f"native:resize-{edge} native=true",
         why=f"Window manager handles {edge} resize request.")

# A focus number is the index of the first observation of that GPUI FocusHandle
# in this case. Walk to each stop, wrap forward and backward, then restore.
for fixture, screen, count, rows in [
    ("small", "den", 17, ("desk",)), ("mixed", "board", 20, DEFAULT), ("bench", "bench", 24, DEFAULT),
    ("crop", "crop", 15, DEFAULT), ("aim", "aim", 18, DEFAULT),
    # The Windows-only Drives control accounts for one extra forward tab.
    ("small", "den", 16, ("linux",)),
]:
    check_key = {
        "den": "key:down den.at=1",
        "board": "key:down board.at=4",
        "bench": "key:p bench.pins#1",
        "crop": "key:d crop.x=0.22",
        "aim": "key:d aim.yaw=2",
    }[screen]
    name = "order.den.linux16" if rows == ("linux",) else "order." + screen
    root(name, fixture, *(f"key:tab focus={i}" for i in range(1, count + 1)),
         "key:tab focus=1", f"key:shift-tab focus={count}", f"key:escape focus=0 {screen}.focus=true place={screen}", check_key,
         rows=rows, why=f"Visit {count} separate {screen} controls, wrap both ways and restore screen focus.")

# Only Next adds a stop in the batch editor. Previous starts disabled.
for mode, kind, count in [("cli", "aim", 16), ("cli", "crop", 10), ("cli", "bench", 20), ("api", "bench", 19)]:
    case(f"windows.{mode}.{kind}.focus", f"standalone.{kind}.{mode}", "key:tab focus~", "key:tab focus~",
         "key:shift-tab focus=1", *(f"key:tab focus={i}" for i in range(2, count + 1)),
         "key:tab focus=1", f"key:shift-tab focus={count}", f"key:shift-tab:{count - 1} focus=1",
         "key:tab focus=2", "key:escape focus=0",
         entry=f"{mode.upper()} {kind} Shell",
         why="Tab and Shift+Tab reach the standalone controls without a pointer.")

root("zoom-report", "small", "key:ctrl-=:3 want=1.75 zoom=1.5", "key:ctrl-=:2 want=2.5 zoom=1.5",
     "key:ctrl-= want=3 zoom=1.5", "click:menu root.menu=true", "click:zoom-1 want=1 zoom=1",
     "key:escape den.focus=true",
     why="At the viewport limit, compare the effective zoom, requested zoom, notification and current setting.")

for name, fixture, opening, overlay in [
    ("menu", "small", "click:menu", "menu"), ("help", "small", "key:f1", "help"),
    ("files", "solo.storage", "click:menu click:files", "files"), ("leave", "busy", "key:ctrl-q", "leaving"),
]:
    root("drop." + name, fixture, *opening.split(), f"drop:video:.02:.98 den.picked=0 root.{overlay}=true",
         why="Do not silently select files behind a modal surface.")

for name, x, y in [("row", .18, .16), ("preview", .90, .15), ("panel", .90, .89), ("gap", .84, .60)]:
    case("den.drop.at." + name, "small", f"drop:video:{x}:{y} den.picked=1 den.at=3",
         why=f"Accept a file dropped over the Videos {name}, as advertised by the empty state.")

# Only the foreground card participates. The root receives focus index 1
# when the first overlay opens. The closed overlay must release focus again.
for name, fixture, opening, overlay, count in [
    ("settings", "small", "click:menu", "menu", 8),
    ("help", "small", "key:f1", "help", 1),
    ("files", "solo.storage", "click:menu click:files", "files", 9),
    ("leave", "busy", "key:ctrl-q", "leaving", 2),
]:
    root("order." + name, fixture, *opening.split(),
         *(f"key:tab focus={i} root.{overlay}=true" for i in range(2, count + 2)),
         "key:tab focus=2", f"key:shift-tab focus={count + 1}", f"key:escape focus=0 root.{overlay}=false",
         why=f"Limit Tab to the {name} card and restore the active screen on Escape.")


def sampled(cases):
    """Replay motion with controlled time steps and a few visual checkpoints."""
    probes = []

    def window(source, times, predicate, prefix=1):
        original = cases[source]
        case = dict(original, id=source + ".sampled", steps=original["steps"][:prefix],
                    expected="Check the stage at the specified elapsed milliseconds and the root transition flags.")
        probes.append(case)
        # GPUI still renders and checks every tick. Only the named instants are
        # visual checkpoints. Stage::advance caps deltas of 100 ms or more.
        tick = 0
        for at in times:
            if at <= tick:
                raise ValueError(f"Non-increasing time in {source}")
            while tick < at:
                dt = min(50, at - tick)
                tick += dt
                case["steps"].append(dict(input=f"wait:{dt}", checks=predicate(tick),
                                          checkpoint=f"at-{at}ms" if tick == at else None))
        return case

    def splash(t):
        checks = [["root.splash", "=", t <= 2100], ["root.landing", "=", 2105 <= t <= 2455],
                  ["place", "=", "den"]]
        if t <= 3300 or t >= 3700:
            checks.append(["root.probe_waiting", "=", t <= 3300])
        return checks

    window("startup.splash", [140, 350, 600, 740, 900, 1100, 1300, 1550, 1900, 2100, 2105,
                            2180, 2280, 2456, 2750, 3050, 3300, 3700], splash)
    window("startup.bad-engine", [175, 351, 1200],
           lambda t: [["root.landing", "=", t <= 350], ["queue.sick", "=", False]], 2)
    ride = [250, 500, 700, 950, 1200, 1900, 3100, 3900, 4900, 6100, 6900, 7000, 7200, 7300]

    def moving(t):
        return [["ride", "=", t < 7000]]

    window("board.ride", ride, moving, 2)
    browser = window("den.rider", ride[:-1], moving, 2)
    # Start the ride after the scripted selection has become the stage subject.
    browser["steps"][2:2] = [
        dict(input="wait:50", checks=[["den.at", "=", 2]], checkpoint="ready" if i == 11 else None)
        for i in range(12)
    ] + [cases["den.rider"]["steps"][3]]
    return probes
