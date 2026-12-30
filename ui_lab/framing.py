"""Shot and panorama manipulation. All coordinates refer to measured GPUI surfaces."""
from spec import ALL, DEFAULT, MINIMUM, STRESS, case


def crop(name, *sequence, fixture="crop", **kw):
    case("crop." + name, fixture, *sequence, **kw)


crop("layout", "click:play crop.play=false", "click:shot+ crop.shot=1", "click:shot- crop.shot=0",
     "click:shape crop.shape=false crop.shape_gap>0", "click:goblin crop.goblin=true crop.shape_gap>0",
     start="crop.shape_gap>0", rows=ALL)
crop("playback", "wait:500 crop.frame=15", "wait:1500 crop.frame=60",
     "wait:2000 crop.frame=120 crop.shot=1", start="crop.loop=false")
crop("next.loop", "click:loop crop.loop=true", "click:shot+ crop.shot=1 crop.frame=120", "wait:1000 crop.shot=1 crop.frame=150",
     "wait:3000 crop.shot=1 crop.frame=120 crop.play=true crop.loop=true", "click:shot- crop.shot=0 crop.frame=0",
     start="crop.play=true crop.loop=false")
crop("row.loop", "click:loop crop.loop=true", "click:1 crop.shot=1 crop.frame=120", start="crop.play=true crop.loop=false")
crop("last.loop", "click:loop crop.loop=true", "click:2 crop.shot=2 crop.frame=240", "wait:3900 crop.frame=357 crop.play=true",
     "wait:66 crop.frame=240 crop.shot=2 crop.play=true", "wait:500 crop.frame=255 crop.play=true",
     "wait:3500 crop.frame=240 crop.shot=2 crop.play=true", start="crop.play=true crop.loop=false")
crop("last.stop", "click:2 crop.shot=2 crop.frame=240 crop.play=true",
     "wait:4000 crop.frame=359 crop.play=false", "click:loop crop.frame=359 crop.loop=true crop.play=false",
     "wait:500 crop.frame=359 crop.play=false")
crop("seek.loop", "click:loop crop.loop=true", "press:scrub:.34 crop.shot=1 crop.frame=122", "drag:scrub:.255 crop.shot=0 crop.frame=91",
     "release:scrub:.255 crop.drag=false", "key:shift-right crop.shot=1 crop.frame=121 crop.play=true",
     "key:shift-left crop.shot=0 crop.frame=91 crop.play=true", start="crop.play=true crop.loop=false")
crop("jump", "click:loop", "click:1 crop.shot=1", "click:2 crop.shot=2", "click:0 crop.shot=0",
     "click:shot- crop.shot=0", "key:down:3 crop.shot=2")
crop("step", "key:space", "key:alt-down crop.shot=1", "key:left crop.frame=119 crop.shot=0",
     "key:right crop.frame=120 crop.shot=1", "key:alt-up crop.shot=0")
crop("single", "click:play", "key:down crop.shot=0", "key:d crop.hand=true", "click:auto crop.hand=false", fixture="crop.single")
crop("restore", "key:d", "click:all crop.rects.2.1.0=0.22", "click:auto crop.x=0.2 crop.hand=true",
     "click:autoall crop.hand=false crop.rects.1.1.0=0.1")
crop("again", "key:d crop.x=0.22", "click:later place=board queue.phases.0=NeedsCrop",
     "click:1", "click:do place=crop crop.x=0.22")
crop("accept", "key:w", "click:done place=crop queue.phases.0=Waiting crop.others=0",
     "click:done place=board queue.phases.1=Waiting")
crop("rest", "key:d", "click:rest place=board queue.phases.0=Waiting queue.phases.1=Waiting")
crop("guard", "hold:enter place=crop queue.phases.0=NeedsCrop", "hold:ctrl-enter place=crop queue.phases.1=NeedsCrop",
     "hold:space crop.play=true", "hold:d:2 crop.x=0.24")
crop("missing", "key:space crop.frame=null", "press:picture crop.drag=false", "release:picture",
     "click:later place=board", start="crop.error^", fixture="crop.missing")
crop("scrub", "key:space", "press:scrub:.05 crop.drag=true crop.frame=18", "drag:scrub:.5 crop.shot=1 crop.frame=180",
     "drag:scrub:1.15 crop.shot=2 crop.frame=359", "release:scrub:1.15 crop.drag=false",
     "press:scrub:.25", "drag:scrub:-.2 crop.frame=0", "release:scrub:-.2 crop.drag=false")
crop("limits", "key:-:8 crop.w=0.6667 crop.h=0.6667", "key:a:20 crop.x=0", "key:w:20 crop.y=0",
     "key:d:25 crop.x=0.3333", "key:s:25 crop.y=0.3333", "key:=:18 crop.w=1 crop.h=1 crop.x=0 crop.y=0")


def picture(name, *sequence, **kw):
    crop("picture." + name, *sequence, **kw)


picture("move", "press:picture:.5:.5 crop.drag=true", "drag:picture:.45:.47 crop.x< crop.y<",
        "drag:picture:1.1:1.1 crop.x=0.28 crop.y=0.28", "release:picture:1.1:1.1 crop.drag=false",
        "right:picture crop.x=0.2 crop.y=0.2 crop.hand=false", rows=STRESS)
picture("floor", "press:picture", "drag:picture:-.1:-.1 crop.x=0 crop.y=0", "release:picture:-.1:-.1 crop.drag=false")
picture("outside", "press:picture:.05:.05 crop.drag=false", "drag:picture:.5:.5 crop.hand=false", "release:picture crop.drag=false")
picture("zoom", "wheel:picture:.5:.5:60 crop.w=0.7", "wheel:picture:.5:.5:-60 crop.w=0.72",
        "wheel:picture:.5:.5:600 crop.w=0.6667", "wheel:picture:.5:.5:-1800 crop.w=1")
picture("full", "press:picture:.6:.5 crop.drag=true crop.w=0.6667", "drag:picture:.5:.5 crop.x<",
        "release:picture crop.drag=false", fixture="crop.full")
picture("preview", "click:goblin crop.goblin=true", "press:picture crop.drag=false", "drag:picture:.3:.3 crop.hand=false",
        "release:picture crop.drag=false", "click:goblin crop.goblin=false")
# 1060 by 728 picture at reference size. Fit the 16:9 video before mapping its
# normalized 0.20..0.92 rectangle. Move targets through the opposite corner.
for name, x, y in [("nw", .20, .20), ("ne", .92, .20), ("sw", .20, .92), ("se", .92, .92)]:
    hit_y = .5 + (y - .5) * (1060 * 9 / 16) / 728
    picture(name, f"press:picture:{x}:{hit_y} crop.drag=true", "drag:picture:.52:.5 crop.w=0.6667 crop.h=0.6667",
            "release:picture:.52:.5 crop.drag=false crop.hand=true")
picture("shift", "press:picture:.2:.254", "shiftdrag:picture:.09:.27 crop.w=0.83 crop.h<0.72",
        "release:picture:.09:.27 crop.drag=false")
picture("unlock", "click:shape", "press:picture:.2:.254", "drag:picture:.09:.27 crop.w=0.83 crop.h<0.72",
        "shiftdrag:picture:.09:.27 crop.w=0.83 crop.h=0.83", "release:picture:.09:.27 crop.drag=false")

crop("scroll.shots", "click:play crop.play=false",
     "wheel:1:.5:.5:-400 crop.shot=0 crop.frame=0 crop.play=false",
     "wheel:1:.5:.5:400 crop.shot=0 crop.frame=0 crop.play=false",
     "click:2 crop.shot=2 crop.frame=240",
     rows=MINIMUM,
     why="Wheeling the short list must not seek or select. Click the last row to seek while paused.")

first = "queue.ids.0=1 queue.phases.0=NeedsCrop crop.others=1 crop.shape_gap>0"
crop("resize.row", "resize:960x640 width=960 height=640 " + first, "click:play crop.play=false crop.shape_gap>0",
     "click:shape crop.shape=false " + first, "click:goblin crop.goblin=true " + first,
     "resize:1440x900 width=1440 height=900 crop.goblin=true crop.shape=false " + first,
     why="Retain English crop controls and their state on shrinking to minimum and growing back.")


def aim(name, *sequence, fixture="aim", **kw):
    case("aim." + name, fixture, *sequence, **kw)


aim("layout", "click:layout-1 aim.config.layout=tb aim.eye=true aim.size=[512,128] aim.film_sizes.0=[512,128]",
    "click:layout-2 aim.config.layout=mono aim.size=[512,256] aim.film_sizes.7=[512,256]",
    "click:layout-0 aim.config.layout=sbs aim.size=[256,256] aim.film_sizes.0=[256,256]",
    start="aim.size=[256,256] aim.film_sizes#8 aligned.aim=true", rows=ALL)
aim("projection", "click:proj-1 aim.config.projection=fisheye", "click:proj-2 aim.config.projection=equirect",
    "click:proj-0 aim.config.projection=hequirect", rows=STRESS)
aim("range", "click:in aim.in=3960", "click:out aim.error=true aim.out=12000", "key:right",
    "click:out aim.out=4960 aim.film_current=true", "click:cell-0 aim.t=4022.5",
    "click:clear aim.in=0 aim.out=12000 aim.film_current=true",
    "key:ctrl-z aim.in=3960 aim.out=4960 aim.film_current=true aim.error=false",
    fixture="aim.check-film")
aim("reverse", "key:o aim.out=3960 aim.film_current=true", "key:right", "key:i aim.in=0 aim.error=true aim.out=3960",
    "key:ctrl-z aim.in=0 aim.out=12000 aim.film_current=true aim.error=false",
    fixture="aim.check-film")
aim("film", *(f"click:cell-{i} aim.t={750+1500*i} aim.eye=true" for i in range(8)))
aim("preview", "click:burst aim.burst=true", "wait:100 aim.burst=true", "wait:650 aim.burst=true",
    "wait:1250 aim.burst=true", "click:burst aim.burst=false")
aim("proof", "click:proof aim.proof=true", "click:proof aim.proof=false", "hover:viewport", "key:v", "key:d aim.proof=false aim.yaw=2",
    "click:proof", "key:left aim.proof=false")
aim("switch", "click:burst", "click:proof aim.burst=false aim.proof=true", "click:burst aim.proof=false aim.burst=true")
aim("scrub", "press:scrub:.25 aim.t=3000 aim.drag=true", "drag:scrub:.5 aim.t=6000",
    "drag:scrub:1.2 aim.t=12000", "release:scrub:1.2 aim.t>11960 aim.drag=false",
    "press:scrub:.5", "drag:scrub:-.2 aim.t=0", "release:scrub:-.2 aim.drag=false aim.t=0")
aim("turn", "press:viewport aim.drag=true", "drag:viewport:.6:.65 aim.yaw<0 aim.pitch>",
    "drag:viewport:1.12:3.5 aim.pitch=90", "release:viewport:1.12:3.5 aim.drag=false aim.past=1",
    "key:ctrl-z aim.pitch=-29.358 aim.yaw=0", rows=STRESS)
# A key under the hand waits for it: undo would leave the drag with another shot.
aim("turn.undo", "key:d aim.yaw=2 aim.past=1", "key:right", "key:c aim.shots=2 aim.past=2", "press:viewport aim.drag=true",
    "drag:viewport:.6:.65 aim.past=3", "key:ctrl-z aim.past=3 aim.drag=true", "drag:viewport:.7:.7 aim.past=3",
    "release:viewport:.7:.7 aim.drag=false aim.past=3", "key:ctrl-z aim.past=2 aim.shots=2 aim.yaw=2")
aim("tap", "click:viewport aim.drag=false aim.yaw=0 aim.past=0")
aim("warning", "resize:960x640 width=960 height=640", "press:viewport aim.drag=true",
    "drag:viewport:1.12:3.5 aim.pitch=90 aim.warning_fits=true",
    "release:viewport:1.12:3.5 aim.drag=false aim.warning_fits=true",
    "key:o aim.out=3960 aim.warning_fits=true", "click:clear aim.out=12000 aim.warning_fits=true",
    rows=("desk", "min", "linux", "linux-min"))
aim("wheel", "wheel:viewport:.5:.5:60 aim.hfov=88", "wheel:viewport:.5:.5:-60 aim.hfov=90",
    "wheel:viewport:.5:.5:3600 aim.hfov=10", "wheel:viewport:.5:.5:-6000 aim.hfov=150")
aim("limit", "key:-:16 aim.hfov=150", "key:=:34 aim.hfov=10", "key:s:35 aim.pitch=-90", "key:d:92 aim.yaw=-176")
aim("pano", "press:panorama aim.drag=true aim.pitch=0", "drag:panorama:.63:.4 aim.yaw>0 aim.pitch>0",
    "drag:panorama:-.1:1.1 aim.pitch=-90", "release:panorama:-.1:1.1 aim.drag=false",
    "key:ctrl-z aim.yaw=0 aim.pitch=-29.358")
aim("pano.fisheye", "click:proj-1", "click:panorama:.55:.47 aim.yaw>0", "key:ctrl-z aim.yaw=0")
for name, lo, hi, default in [("hfov", 10, 150, 90), ("vfov", 10, 150, "null"), ("roll", -180, 180, 0), ("lens", 120, 360, 180)]:
    p = "aim." + name
    aim(name, *(["click:proj-1"] if name == "lens" else []),
        f"click:{name}:.9 {p}={default} aim.drag=false aim.past%", f"press:{name}:.01 {p}={lo} aim.drag=true",
        f"drag:{name}:.3 {p}>{lo} {p}<{hi}", f"drag:{name}:1.15 {p}={hi}",
        f"release:{name}:1.15 {p}={hi} aim.drag=false", f"double:{name}:.9 {p}={default}")
aim("focus", "key:tab:6 aim.focus=false", "key:right aim.config.layout=tb", "key:tab", "key:right aim.config.projection=fisheye",
    "key:tab", "key:right aim.hfov=91", "key:left aim.hfov=90", "key:tab", "key:right aim.vfov^",
    "key:tab", "key:right aim.roll=1", "key:tab", "key:left aim.lens=179", "key:escape aim.focus=true")
aim("clips", "click:clip- aim.idx=0", "key:w", "click:clip+ aim.idx=1 aim.past=0", "click:clip+ aim.idx=1",
    "click:clip- aim.idx=0 aim.pitch=-27.358", "click:notvr aim.idx=1", "click:done closed=true calls@answer", fixture="standalone.aim")
aim("park", "key:d aim.yaw=2", "key:escape place=board", "click:do place=aim aim.yaw=2")
aim("skip", "click:notvr queue.aim.skip=true queue.aim.touched=true place=board")
aim("accept", "key:a", "click:done queue.aim.skip=false queue.aim.aim.yaw=-2 queue.aim.touched=true place=board")
aim("error", "click:proof aim.proof=false", "click:burst aim.burst=false", "key:escape place=board",
    fixture="aim.missing", start="aim.error=true aim.eye=false")
aim("held", "hold:k place=aim queue.phases.0=NeedsAim", "hold:enter place=aim queue.phases.0=NeedsAim", "hold:w:2 aim.pitch=-25.358")

aim("scroll.rack", "click:proj-1 aim.config.projection=fisheye aim.lens=180",
    "wheel:rack:.8:.5:-400 aim.lens=180 aim.hfov=90",
    "press:lens:.01 aim.lens=120 aim.drag=true", "release:lens:.01 aim.lens=120 aim.drag=false",
    "double:lens aim.lens=180", "wheel:rack:.8:.5:400 aim.lens=180",
    "click:proj-0 aim.config.projection=hequirect",
    rows=MINIMUM,
    why="Reach the fisheye lens below the fold, edit and reset it, then return to the first projection.")
aim("scroll.focus", "key:tab:7 aim.focus=false",
    "key:right aim.config.projection=fisheye", "key:tab:3 aim.focus=false",
    "key:tab focus~", "key:left aim.lens=179", "wheel:rack:.8:.5:-400 aim.lens=179",
    "key:right aim.lens=180", "key:escape aim.focus=true",
    rows=MINIMUM,
    why="Tab to the lens, change it without a pointer and check focus and value before and after scrolling.")
aim("resize.warning", "resize:960x640 width=960 height=640", "press:viewport aim.drag=true",
    "drag:viewport:1.12:3.5 aim.pitch=90", "release:viewport:1.12:3.5 aim.pitch=90 aim.drag=false",
    "resize:1440x900 width=1440 height=900 aim.pitch=90",
    why="Check the extreme pitch warning at minimum English width and after restoring the desktop.")

crop("edit-shots", "click:play", "click:scrub:.25 crop.frame=90", "click:split crop.shot=1 crop.rects#4 crop.play=false",
     "key:d crop.x=0.22 crop.one_row=true", "key:delete crop.rects#3 crop.x=0.2", "key:ctrl-z crop.rects#4 crop.x=0.22",
     "click:all crop.rects#4", "click:autoall crop.rects#3 crop.hand=false", "click:undo crop.rects#4", rows=ALL)
crop("restore-cut", "click:1", "key:delete crop.rects#2", "click:later place=board", "click:1", "click:do place=crop crop.rects#2",
     "click:scrub:.34", "key:c crop.shot=1 crop.frame=120 crop.x=0.2 crop.rects#3", "key:c crop.rects#3",
     "click:auto crop.x=0.1", "click:join crop.rects#2", "click:autoall crop.rects#3 crop.rects.1.1.0=0.1")
crop("exact", "click:play", "click:scrub:.34", "key:c crop.frame=122 crop.rects#4",
     "key:right", "key:c crop.frame=123 crop.rects#5")
crop("faint-exact", "click:play", "click:1", "key:delete crop.rects#2", "click:scrub:.34", "key:left", "key:c crop.frame=121 crop.rects#3")
crop("locked", "click:1", "key:delete crop.rects#3", "click:join crop.rects#3", fixture="crop.locked")
crop("many-shots", "click:play", "click:scrub:.91 crop.shot>300 crop.rects#360",
     "key:delete crop.rects#359", "key:ctrl-z crop.rects#360", fixture="crop.hundreds")
crop("draw-across", "press:picture", "wait:4100 crop.shot=1", "drag:picture:.55:.55", "release:picture",
     "click:play crop.rects.0.1.0>0.2 crop.rects.1.1.0=0.1", "key:ctrl-z crop.shot=0 crop.hand=false")

aim("edit-shots", "click:in", "key:right", "key:c aim.shots=2", "key:d aim.yaw=2",
    "key:right aim.one_row=true", "click:roll:.5 aim.roll>0", "key:= aim.hfov=85",
    "key:up aim.yaw=0 aim.roll=0 aim.hfov=90", "click:join aim.shots=2", "key:down aim.yaw=2 aim.hfov=85",
    "key:delete aim.shots=1 aim.yaw=0 aim.hfov=90", "click:undo aim.shots=2 aim.yaw=2", rows=ALL)
aim("exact", "click:scrub:.25", "click:split aim.shots=2", "key:. aim.t>3000", "key:c aim.shots=3",
    "key:, aim.t=3000", "key:delete aim.shots=2", "key:ctrl-z aim.shots=3")
aim("near-split", "click:scrub:.25", "key:c aim.shots=2 aim.t=3000", "click:scrub:.26", "key:c aim.shots=3 aim.t>3100")
aim("hard-cut", "click:scrub:.25", "key:c aim.shots=2 aim.t>3100", "key:d aim.yaw=2", "key:up aim.yaw=0",
    "key:down aim.t>3100", "key:ctrl-z", "key:ctrl-z aim.shots=1", "click:scrub:.25", "key:.", "key:c aim.shots=2 aim.t<3040",
    fixture="aim.hard-cut")
aim("hidden", "click:scrub:.25", "key:c aim.shots=2", "key:right", "key:i", "click:scrub:.1",
    "key:c aim.shots=2", "click:clear", "key:down aim.t=3000", "click:join aim.shots=1")
aim("later-shots", "key:c", "key:a", "click:later place=board", "click:do place=aim aim.shots=2 aim.config.pending=true",
    "key:right aim.yaw=-2", "click:done queue.aim.pending=false")

aim("short-loop", "click:scrub:.25", "key:c", "key:.", "key:c", "key:up", "click:burst aim.burst=true aim.burst_frames=1")
