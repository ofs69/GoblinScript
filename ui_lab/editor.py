"""Bench playback, editing, absolute/relative time, comparisons and recovery."""
from spec import ALL, DEFAULT, STRESS, case


def bench(name, *sequence, fixture="bench", **kw):
    case("bench." + name, fixture, *sequence, **kw)


bench("layout", "click:points bench.points=true", "click:crop bench.crop=true", "click:loud bench.loud=false",
      "click:points bench.points=false bench.crop=true", rows=ALL, fixture="bench.long", start="aligned.style=true")
bench("speed-warning", "click:maxspeed-slide:.10 bench.near=true bench.transport%",
      "key:ctrl-z bench.near=false bench.transport%", fixture="bench.points.fine", start="bench.near=false", rows=ALL)
bench("resize", "resize:960x640 width=960 height=640 bench.points=true", "resize:1920x1080 width=1920 height=1080",
      "resize:1280x720 width=1280 height=720", fixture="bench.points.fine")
bench("preview", "click:play bench.play=true", "wait:100 bench.frame=123", "wait:300 bench.frame=132",
      "wait:600 bench.frame=150", "click:play bench.play=false", "wait:300 bench.frame=150", start="bench.frame=120", rows=STRESS)
bench("paused-step", "click:play", "wait:200", "key:right bench.frame=127 bench.play=false",
      "click:prev bench.time<", "click:next bench.time>")
bench("rates", *(f"click:rate-{i} bench.rate={v}" for i, v in enumerate([0.25, 0.5, 1, 2])),
      "click:play", "wait:200 bench.frame=132", "click:rate-1", "wait:400 bench.frame=138", fixture="bench.points")
bench("rates.limit", "key:,:6 bench.rate=0.1", "key:.:9 bench.rate=2", "key:.:2 bench.rate=2")
bench("limits", "key:home", "key:left bench.frame=0", "key:shift-left bench.frame=0", "key:end",
      "key:right bench.frame=359", "key:shift-right bench.frame=359", "key:down bench.frame=359",
      "key:home bench.frame=0", "key:space bench.play=true", "wait:12000 bench.frame=359 bench.play=false")
bench("repeat", "hold:space bench.play=false", "hold:enter bench.idx=0", "hold:escape place=bench",
      "hold:right:3 bench.frame=123", "hold:down bench.frame=123")
bench("missing", "key:space bench.play=null", "key:left bench.frame=null", "key:escape place=board",
      fixture="bench.missing", start="bench.error^ bench.frame=null")
bench("loading", "key:p bench.pins#0 bench.said=null", "key:shift-up bench.pins#0", "click:intensity-more bench.params.intensity=1",
      "click:intensity-slide:.8 bench.params.intensity=1 bench.drag=false", "click:model bench.pack=Atlas",
      "press:strip:.5:.68 bench.drag=false", "release:strip:.5:.68", "midpress:strip:.5:.5 bench.drag=false", "midrelease:strip:.5:.5",
      "press:gauge:.5:.5 bench.drag=false", "release:gauge:.5:.5", "key:tab:12 bench.undo=0", "key:escape", "key:ctrl-z bench.undo=0 bench.written=false",
      "key:escape place=board", fixture="bench.loading.points", start="bench.ready=false bench.actions=null",
      why="Nothing can be changed before the script is here, and leaving always works.")
bench("scripts", "click:script- bench.idx=0", "click:script+ bench.idx=1", "click:script+ bench.idx=1",
      "click:script- bench.idx=0", "click:onward bench.idx=1", "click:onward place=board")
bench("model", "click:model aligned.picker=true", "click:model-1 bench.pack=Birch bench.written=true",
      "click:model aligned.picker=true", "click:model-0 bench.pack=Atlas", "key:ctrl-z bench.pack=Birch", rows=ALL)
bench("favorite", "click:model", "click:favorite-1 bench.pack=Atlas bench.written=false bench.undo=0 settings.favorite=Birch",
      "click:model-1 bench.pack=Birch", "key:ctrl-z bench.pack=Atlas settings.favorite=Birch", "key:escape place=board settings.favorite=Birch")
bench("separate", "key:p bench.pins#1 bench.said^", "click:script+ bench.idx=1 bench.pins#0 bench.undo=0 bench.said=null",
      "key:delete bench.cuts#1", "click:script- bench.pins#1 bench.undo=1", "key:ctrl-z bench.pins#0 bench.cuts#0")
bench("history", "key:p bench.pins#1 bench.said^", "key:p bench.pins#0 bench.said=null", "key:ctrl-z bench.pins#1",
      "key:shift-up bench.pins.0.pos=30 bench.redo=0", "key:ctrl-y bench.redo=0 bench.pins.0.pos=30")
bench("pin", "key:space", "key:p bench.pins.0.at=4000 bench.play=false bench.written=true bench.said^",
      "key:delete bench.pins#0 bench.said=null", "key:ctrl-z bench.pins#1")
bench("tracker", "key:space", "click:10 bench.play=false bench.time=2500", "wheel:10:.3:.5:-350 bench.point_scroll<0",
      "key:end bench.time>11900", "click:48 bench.frame=359", fixture="bench.points")
bench("overview", "press:overview:.02 bench.drag=true bench.time<300", "drag:overview:.5 bench.time=6000",
      "drag:overview:1.2 bench.frame=359", "release:overview:1.2 bench.drag=false",
      "wheel:overview:.5:.5:60 bench.time<", "wheel:overview:.5:.5:-60 bench.frame=359")
bench("overview.zero", "press:overview:.87 bench.time>9000", "drag:overview:-.1 bench.frame=0",
      "release:overview:-.1 bench.drag=false")
bench("overview.middle", "midpress:overview:.5 bench.drag=true bench.time=6000", "middrag:overview:.02 bench.time<300",
      "midrelease:overview:.02 bench.drag=false", "middrag:overview:.5 bench.time<300")
bench("gauge", "press:gauge:.5:.5 bench.drag=true bench.held^ bench.pins#0 bench.undo=0", "drag:gauge:.5:-.2 bench.held.pos=100",
      "drag:gauge:.5:1.1 bench.held.pos=0 bench.written=false", "release:gauge:.5:1.1 bench.drag=false bench.undo=1 bench.pins.0.pos=0 bench.saved_matches=true",
      "key:ctrl-z bench.pins#0", fixture="bench.points")


def strip(name, *steps, **kw):
    bench("strip." + name, *steps, **kw)


strip("seek", "click:strip:.65:.5 bench.time>5499.99 bench.time<5500.01", "click:strip:.01:.5 bench.time<1000")
strip("pan", "press:strip:.5:.5 bench.drag=true", "drag:strip:.4:.5 bench.time=5000", "drag:strip:1.1:.5 bench.frame=0",
      "release:strip:1.1:.5 bench.drag=false bench.undo=0")
strip("middle", "midpress:strip:.5:.68 bench.drag=true bench.held=null", "middrag:strip:.4:.2 bench.time=5000",
      "middrag:strip:1.1:.5 bench.frame=0", "midrelease:strip:1.1:.5 bench.drag=false bench.undo=0 bench.pins#0 bench.cuts#0")
strip("middle.click", "midpress:strip:.65:.5", "midrelease:strip:.65:.5 bench.drag=false bench.time=4000 bench.undo=0")
strip("wheel", "wheel:strip:.5:.5:60 bench.span=8", "wheel:strip:.5:.5:-60 bench.span=10",
      "wheel:strip:.5:.5:3000 bench.span=1", "wheel:strip:.5:.5:-3000 bench.span=180")
strip("zoom", "key:z:10 bench.span=1", "key:shift-z:15 bench.span=180", "key:shift-z bench.span=180")
strip("pin", "double:strip:.51:.55 bench.pins#1 bench.pins.0.at=4100 bench.undo=1",
      "right:strip:.51:.55 bench.pins#0", "key:ctrl-z bench.pins#1")
strip("pin-clamp", "double:strip:.02:.01 bench.pins.0.pos=100 bench.pins.0.at=0",
      "double:strip:.98:.99 bench.pins.1.pos=0")
strip("hit", "click:strip:.5:.68 bench.time=4000 bench.undo=0", "right:strip:.5:.68 bench.cuts#1",
      "key:ctrl-z bench.cuts#0", "right:strip:.5:.5 bench.cuts#0")
strip("threshold", "press:strip:.5:.68", "drag:strip:.502:.68 bench.pins#0",
      "release:strip:.502:.68 bench.undo=0 bench.time=4000")
strip("vertex", "press:strip:.5:.68 bench.drag=true", "drag:strip:.51:.35 bench.held.at=4100 bench.held.pos>60 bench.pins#0 bench.written=false",
      "drag:strip:.6:-.12 bench.held.at=4220 bench.held.pos=100 bench.shown_4250=75",
      "release:strip:.6:-.12 bench.drag=false bench.undo=1 bench.pins.0.at=4220 bench.shown_4250=75 bench.saved_4250=75 bench.saved_matches=true",
      "key:ctrl-z bench.pins#0 bench.cuts#0",
      why="A point follows the pointer up to the one beside it, moves nothing else, and is written when it is let go.")
strip("constrain", "press:strip:.5:.68 bench.drag=true", "shiftdrag:strip:.63:.4 bench.held.at=4000 bench.held.pos>50",
      "release:strip:.63:.4 bench.drag=false bench.pins.0.at=4000", "key:ctrl-z bench.pins#0")
strip("redo", "right:strip:.5:.68 bench.cuts#1", "key:ctrl-z bench.cuts#0 bench.redo=1",
      "click:strip:.5:.68 bench.redo=1 bench.undo=0", "key:ctrl-y bench.cuts#1", why="A click on a point leaves the redo steps alone.")


def compare(name, *sequence, fixture="bench", **kw):
    case("compare." + name, fixture, *sequence, **kw)


VS = ("click:versus bench.versus=true", "click:rival-1 bench.rival.Model=Birch")
# The synthetic curves differ at 250 and 4250 ms. Only the latter is inside
# the offered passage. Inspect the displayed line before checking the saved file.
TRY = (*VS, "click:here bench.trial.from=4150 bench.trial.to=5850 bench.shown_4250=50 bench.shown_250=75 bench.written=false")
COMMITTED = "bench.shown_4250=50 bench.shown_250=75 bench.saved_4250=50 bench.saved_matches=true"
compare("toggle", *VS, "click:rival-0 bench.rival=None", "click:versus bench.versus=false")
compare("none", "key:x bench.pack=Atlas bench.rival=None bench.said^", "key:u bench.trial=null bench.versus=true")
compare("model", *VS, "click:model", "click:model-1 bench.pack=Birch bench.rival.Model=Atlas",
        "key:ctrl-z bench.pack=Atlas bench.rival.Model=Birch", "key:ctrl-y bench.pack=Birch bench.rival.Model=Atlas",
        "click:swap bench.pack=Atlas bench.rival.Model=Birch")
compare("swap", *VS, "hold:x bench.pack=Atlas", "click:swap bench.pack=Birch bench.rival.Model=Atlas",
        "key:ctrl-z bench.pack=Atlas bench.rival.Model=Birch", "key:ctrl-y bench.pack=Birch bench.rival.Model=Atlas")
compare("diff", *VS, "click:diff+ bench.time>", "click:diff- bench.time<")
compare("diff-altgr", *VS, "key:altgr-] bench.time>", "key:altgr-[ bench.time<")
compare("pin", "click:versus", "click:keep bench.kept=true bench.kept_intensity=1 bench.said^",
        "click:intensity-more bench.params.intensity=1.1 bench.said=null",
        "click:rival-0 bench.rival=None", "click:rival-2 bench.rival=Pinned",
        "click:swap bench.params.intensity=1 bench.rival=Pinned bench.kept_intensity=1.1",
        "key:ctrl-z bench.params.intensity=1.1 bench.rival=Pinned bench.kept_intensity=1",
        "key:ctrl-y bench.params.intensity=1 bench.rival=Pinned bench.kept_intensity=1.1")
compare("prior", "click:versus", "click:rival-2 bench.rival=Before", "click:swap bench.pack=Atlas bench.said^", fixture="bench.previous")
compare("file", "click:versus", "click:rival-file calls@picker bench.rival.File=compare.funscript",
        "click:swap bench.pack=Atlas bench.said^")
compare("cancel", "click:versus", "click:rival-file calls@picker bench.rival=None", fixture="bench.cancel")
compare("drop", "drop:script bench.rival.File=compare.funscript bench.versus=true")
compare("invalid", "drop:badscript bench.rival=None bench.said^")
compare("video", "drop:video place=den den.picked=1")
compare("discard", *TRY, "click:discard bench.trial=null bench.passages#0 bench.shown_4250=75 bench.written=false")
compare("keys", *TRY, "key:escape place=bench bench.trial=null bench.shown_4250=75 bench.written=false",
        "key:u bench.shown_4250=50 bench.written=false", f"key:enter bench.idx=0 bench.passages#1 {COMMITTED}")
compare("apply", *TRY, f"click:apply bench.trial=null bench.passages#1 {COMMITTED}",
        "click:passage-0 bench.time=4150 bench.saved_matches=true",
        "click:unpassage-0 bench.passages#0 bench.shown_4250=75 bench.saved_4250=75 bench.saved_matches=true",
        f"key:ctrl-z bench.passages#1 {COMMITTED}", rows=STRESS)
compare("first", *TRY, "press:strip:.415:.45 bench.drag=true", "drag:strip:.6:.45 bench.trial.from=5350",
        "drag:strip:-.1:.45 bench.trial.from=0", "release:strip:-.1:.45 bench.drag=false")
compare("last", *TRY, "press:strip:.585:.45 bench.drag=true", "drag:strip:.2:.45 bench.trial.to=4650",
        "drag:strip:1.3:.45 bench.trial.to=12000", "release:strip:1.3:.45 bench.drag=false")
compare("disabled", *TRY, "press:strip:.415:.4", "drag:strip:.35:.4 bench.trial.from<4150",
        "release:strip:.35:.4 bench.trial.from=3500 bench.trial.to=5850", "click:here bench.trial% bench.passages#0",
        "key:u bench.trial% bench.trial.from=3500 bench.trial.to=5850 bench.passages#0")
compare("switch", *TRY, "click:script+ bench.idx=1 bench.trial=null")
