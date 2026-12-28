"""Independent ranges and restore oracles for the editor. Each slider uses actual hitboxes."""
from spec import STRESS, case


# Min, max, notch, displayed value after double-click.
NUMBERS = {
    "intensity": (0.5, 2, 0.1, 1),
    "maxspeed": (0, 1000, 10, 600),
    "rangelo": (0, 95, 1, 0),
    "rangehi": (5, 100, 1, 100),
    "envseed": (0, 99, 1, 4781),
    "depthdose": (0, 1, 0.05, 0.6),
    "depthwindow": (0, 60, 1, 10),
    "stillfloor": (0, 60, 1, 0.02),
    "dwellconf": (0, 1, 0.05, 0.35),
    "cutease": (10, 600, 10, 250),
    "gap": (0, 60, 1, 10),
    "rate": (1, 300, 5, 50),
    "amp": (1, 50, 1, 18),
    "modelw": (0, 1, 0.05, 1),
    "keepfor": (0, 10, 0.5, 1),
    "keepspeed": (0, 200, 5, 45),
    "garbage": (0, 30, 0.5, 5),
    "seamfade": (0, 5, 0.1, 0),
    "sway": (0, 1, 0.05, 0.15),
    "swayperiod": (1, 60, 1, 16),
    "burst": (1, 32, 1, 4),
    "rest": (0, 20, 0.5, 2),
}
PICKS = {
    "depth": ["off", "subtle", "even", "locked"],
    "stillness": ["low", "normal", "high"],
    "dwells": ["cautious", "normal", "eager"],
    "style": ["composed", "level"],
    "cutsmooth": ["on", "off"],
    "filler": ["off", "subtle", "steady", "bursts"],
    "pattern": ["steady", "burst"],
}


def knobs(name, *sequence, fixture="bench.fine", **kw):
    case("knobs." + name, fixture, *sequence, **kw)


for k, (lo, hi, step, default) in NUMBERS.items():
    prep = []
    if k.startswith("depth"):
        prep = ["click:depth-2 bench.params.depth=even"]
    if k in list(NUMBERS)[11:]:
        prep = ["click:filler-3 bench.params.filler=bursts"]
    p = "bench.params." + k
    slider = k + "-slide"
    knobs(k, *prep, f"press:{slider}:.01 {p}={lo} bench.drag=true",
          f"drag:{slider}:.32 {p}>{lo} {p}<{hi}", f"drag:{slider}:1.15 {p}={hi}",
          f"release:{slider}:1.15 bench.drag=false {p}={hi}",
          f"click:{k}-more {p}={hi}", f"click:{k}-less {p}={round(hi-step, 6)}",
          f"click:{k}-more {p}={hi}", f"double:{slider} {p}={default} bench.drag=false",
          why=f"{k} clamps at {lo} and {hi}, steps by {step} and resets to {default}.")
for k, opts in PICKS.items():
    prep = ["click:filler-2", "wheel:rack:.8:.5:-680 bench.scroll<0"] if k == "pattern" else []
    knobs(k, *prep, *(f"click:{k}-{i} bench.params.{k}={opts[i]}" for i in [*range(1, len(opts)), 0]),
          why=f"Visit every {k} preset and restore {opts[0]}.")
for k in ["intensity", "depth", "stillness", "cutsmooth", "filler"]:
    knobs("open." + k, f"click:k-{k} bench.fine=1 bench.drawers@{k}", f"click:k-{k} bench.fine=0", fixture="bench")

knobs("rack", "wheel:rack:.8:.5:-680 bench.scroll<0", "wheel:rack:.8:.5:700 bench.scroll=0",
      "key:f bench.fine=0", "key:f bench.fine=5", rows=STRESS)
knobs("range", "click:rangelo-slide:.65 bench.params.rangelo=0 bench.undo=0 bench.drag=false",
      "press:rangelo-slide:.2 bench.drag=true", "drag:rangelo-slide:1.15 bench.params.rangelo=95",
      "release:rangelo-slide:1.15 bench.params.rangelo=95 bench.drag=false bench.undo=1",
      "click:rangehi-slide:.01 bench.params.rangehi=100", "double:rangelo-slide:.9 bench.params.rangelo=0",
      "click:rangehi-slide:.01 bench.params.rangehi=5", "click:rangelo-slide:.5 bench.params.rangelo=0",
      "click:rangelo-slide:.99 bench.params.rangelo=0 bench.undo%")
knobs("disabled.depth", "click:depthdose-more bench.params.depthdose=0 bench.undo=0",
      "click:depthwindow-slide bench.params.depthwindow=0 bench.undo=0", "click:depth-2 bench.params.depthdose=0.6")
knobs("disabled.style", "click:style-1 bench.params.style=level",
      "click:stillness-2 bench.params.stillness=normal bench.undo%", "click:dwells-0 bench.params.dwells=normal bench.undo%",
      "click:dwellconf-less bench.params.dwellconf=0.35 bench.undo%")
knobs("disabled.filler", "click:rate-more bench.params.rate=40 bench.undo=0",
      "click:amp-slide bench.params.amp=15 bench.undo=0", "wheel:rack:.8:.5:-680", "click:pattern-1 bench.params.pattern=steady",
      "click:filler-2", "click:burst-more bench.params.burst=4 bench.undo%", "click:rest-less bench.params.rest=2 bench.undo%")
knobs("undo", "press:intensity-slide:.02", "drag:intensity-slide:.2", "drag:intensity-slide:.5",
      "release:intensity-slide:.5 bench.undo=1", "key:ctrl-z bench.params.intensity=1 bench.undo=0",
      "key:ctrl-y bench.redo=0 bench.params.intensity>1")
knobs("persistent-override", "click:maxspeed-less bench.params.maxspeed=590", "key:f bench.fine=0",
      "hover:n-intensity", "click:k-intensity bench.fine=1", "click:maxspeed-more bench.params.maxspeed=600")
knobs("collapse", "click:maxspeed-less", "click:k-intensity bench.fine=4", "hover:n-intensity",
      "click:k-intensity bench.fine=5", "click:maxspeed-more bench.params.maxspeed=600", why="A group with a change in it closes and says how many there are.")
knobs("smoothing", "click:cutease-less bench.params.cutease=240", "click:cutsmooth-0 bench.params.cutease=240 bench.undo=1",
      "click:cutsmooth-1 bench.params.cutease=0", "click:cutsmooth-0 bench.params.cutease=240", "key:ctrl-z bench.params.cutsmooth=off",
      why="Smoothing comes back on at the cut speed it had.")
knobs("focus", "key:tab:7 bench.focus=false", "key:right bench.pack=Birch", "key:left bench.pack=Atlas",
      "key:tab:2", "key:right bench.params.intensity=1.1", "key:shift-right bench.params.intensity=2",
      "key:shift-left bench.params.intensity=1", "key:left bench.params.intensity=0.9",
      "key:escape bench.focus=true", fixture="bench")
knobs("reset", "click:intensity-more bench.params.intensity=1.1", "click:depth-3", "click:model", "click:model-1", "key:p",
      "click:reset bench.params.intensity=1 bench.params.depth=off bench.pack=Atlas bench.pins#0 bench.said^ bench.said~",
      "key:ctrl-z bench.pack=Birch bench.pins#1 bench.said=null")
