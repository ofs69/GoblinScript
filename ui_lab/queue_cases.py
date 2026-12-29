"""Queue actions, phase transitions, interruptions and restoration."""
from spec import ALL, DEFAULT, MOTION, STRESS, case


def board(name, *steps, fixture="mixed", **kw):
    case("board." + name, fixture, *steps, **kw)


PHASES = ["Checking", "Waiting", "Working", "NeedsAim", "NeedsCrop", "Ready", "Skipped", "Failed", "Stopped"]
board("mixed", "click:3 board.at=2", "click:details board.details=true", "click:details board.details=false",
      "click:8 board.at=7", start=" ".join(f"queue.phases.{i}={v}" for i, v in enumerate(PHASES)), rows=ALL)
board("speed", "click:3 board.speed=4.8×", "click:6 board.speed=2.4×", "click:4 board.speed=null",
      "click:8 board.speed=null")
board("empty", "click:den place=den", fixture="board", start="queue.n=0")
board("empty-open", "key:enter place=den", fixture="board")
board("count", *(f"click:kind-{i} board.at={k}" for i, k in enumerate([4, 2, 0, 5, 7, 8])),
      "click:kind-5 board.at=6", "click:kind-2 board.at=0", "click:kind-2 board.at=1")
board("long", "hover:1", "click:1 board.at=0", "wheel:card board.at=0", fixture="mixed.long", rows=STRESS)
board("many", "wheel:1:.3:.5:-630 board.scroll<0", "key:end board.at=199", "key:down board.at=199",
      "key:home board.at=0", "key:shift-up queue.ids.0=1 board.at=0", fixture="many")
board("next", "click:next place=aim", "click:done place=crop queue.phases.3=Waiting",
      "click:done place=board queue.phases.4=Waiting", "click:next place=bench")
board("repeated", "hold:space place=board board.at=3", "key:enter place=aim", "hold:k place=aim", "key:escape place=board")
board("empty-repeat", "key:space place=board board.at=0", fixture="jobs")
for i, phase in enumerate(PHASES):
    pre = f"click:{i+1} board.at={i} queue.phases.{i}={phase}"
    if i < 3:
        board(f"blocked.{phase.lower()}", pre, f"key:enter place=board queue.phases.{i}={phase} queue.n=9")
    elif i < 6:
        dest = ["aim", "crop", "bench"][i - 3]
        board("open." + dest, pre, f"click:do place={dest}")
        board("double." + dest, f"double:{i+1} place={dest}")
        if i < 5:
            board("inline." + dest, f"click:do-{i} place={dest} board.at={i}")
    else:
        board(f"retry.{phase.lower()}", pre, f"click:do queue.phases.{i}=Checking queue.held=false")
        if i > 6:
            board(f"recheck.{phase.lower()}", pre, f"key:enter queue.phases.{i}=Checking")
    if i < 5:
        board("stop." + phase.lower(), pre, "click:stop " + (
            "queue.stop=true queue.phases.2=Working" if i == 2 else f"queue.phases.{i}=Stopped queue.stop=false"))
board("protect", "click:7", "key:enter board.main=true queue.phases.6=Skipped",
      "key:escape board.focus=true queue.phases.6=Skipped",
      "key:enter board.main=true", "key:enter queue.phases.6=Checking board.focus=true")
board("protect-double", "double:7 board.at=6 board.focus=true board.main=false queue.phases.6=Skipped",
      "key:space queue.phases.6=Skipped")
board("hold", "click:hold queue.held=true queue.phases.2=Working", "click:hold queue.held=false")
board("works", "wait:200 busy=true moon<1", "click:8 board.at=7 busy=true", "click:6 board.at=5 busy=true",
      why="The goblin works while a video is drafted, whichever one the cursor is on, and the moon is as full as the queue is done.")
board("works-preparing", "wait:200 toil=Crank", "click:6 board.at=5", *["wait:90"] * 12, "wait:90 toil=Forge", "click:8 board.at=7", *["wait:90"] * 12,
      "wait:90 toil=Crank", fixture="mixed.preparing", why="He cranks the projector while a video is prepared, and has the anvil on the towers.")
board("works-reading", "wait:90", *["wait:90"] * 6, "wait:90 toil=Lantern", "click:6 board.at=5", *["wait:90"] * 12, "wait:90 toil=Forge",
      fixture="mixed.reading", why="He runs over the hills with a lantern while the motion is read, whichever video the cursor is on.")
for stage, toil in (("cutting", "Snip"), ("cropping", "Search")):
    board("works-" + stage, *["wait:90"] * 6, f"wait:90 toil={toil}", fixture="mixed." + stage,
          why="Each stage of a draft that takes a while has a job of its own.")
board("works-done", "worker:begin queue.phases.0=Working", "wait:200 busy=true moon<1", "worker:complete queue.phases.0=Ready",
      "wait:200 busy=false", *["wait:90"] * 12, "wait:90 toil=Cheer", fixture="jobs", rows=MOTION, why="He cheers when a script is done.")
board("works-failed", "worker:begin queue.phases.0=Working", "wait:200 busy=true", "worker:fail queue.phases.0=Failed",
      "wait:200 busy=false", *["wait:90"] * 12, "wait:90 toil=Puzzle", fixture="jobs", rows=MOTION, why="His lantern goes out when a draft fails.")
board("asks", "key:escape place=board", *["wait:90"] * 10, "wait:90 busy=false toil=Ask", fixture="aim", why="He asks for the answer that everything waits for.")
board("trust", "click:5", "click:trust queue.phases.4=Waiting place=board")
board("cancel", "click:1", "click:stop queue.stop=true", "worker:cancelled queue.phases.0=Stopped",
      "click:do queue.stop=false queue.phases.0=Checking", "worker:checked queue.phases.0=Waiting",
      "worker:begin queue.phases.0=Working", "worker:complete queue.phases.0=Ready", fixture="busy")
board("fail", "worker:begin queue.phases.0=Working", "worker:fail queue.phases.0=Failed", "click:do queue.phases.0=Checking",
      fixture="jobs")
board("blocked-remove", "click:3", "key:delete queue.n=9 board.gone=false queue.phases.2=Working")
board("undo", "click:remove queue.n=8 board.gone=true", "click:undo queue.n=9 board.gone=false queue.ids.3=4")
board("expire", "click:remove queue.n=8 board.gone=true", "wait:8000 board.gone=true", "wait:1 board.gone=false",
      "key:ctrl-z queue.n=8")
board("clear", "click:clear queue.n=7 board.gone=true queue.phases.5=Failed", "click:undo queue.n=9 queue.phases.6=Skipped")
RESTORED = "queue.n=9 queue.ids=[1,2,3,4,5,6,7,8,9] board.gone=false"
board("remove-two", "key:delete queue.n=8 queue.ids.3=5 board.gone=true",
      'key:delete queue.n=7 queue.ids.3=6 board.notice@"2"', f"key:ctrl-z {RESTORED}")
board("remove-clear", "key:delete queue.n=8", 'click:clear queue.ids=[1,2,3,5,8,9] board.notice@"3"',
      f"click:undo {RESTORED}")
board("log", "click:8", "click:log calls@open")
board("reveal", "click:reveal calls@reveal")
board("storage", "click:files root.files=true", "key:escape board.focus=true", fixture="ready.storage")
board("confirm", "click:free board.sure=1", "click:2 board.sure=null queue.cache#4", fixture="ready.storage")
board("free", "click:free board.sure=1 queue.cache#4", "click:free board.sure=null",
      "wait:150 queue.cache#3 queue.ready.0=false", "click:do queue.phases.0=Waiting",
      "worker:begin", "worker:complete place=bench queue.ready.0=true", fixture="ready.storage")
board("re-crop", "click:recrop place=crop crop.again=true", "key:d crop.hand=true",
      "click:done place=board queue.phases.0=Checking queue.opts.overwrite=true", fixture="ready")
board("re-crop-cancel", "click:recrop place=crop", "key:w", "click:later place=board queue.phases.0=Ready", fixture="ready")
board("re-crop-first", "click:1", "click:recrop queue.phases.0=Checking board.focus=true queue.opts.overwrite=false", "worker:checked queue.phases.0=Waiting",
      "worker:begin queue.phases.0=Working", "worker:asks place=crop crop.again=false queue.phases.0=NeedsCrop",
      "click:done place=crop queue.phases.0=Waiting", fixture="batch", why="A failed video is taken to its crop, and the check comes up by itself.")
board("re-crop-away", "click:1", "click:recrop queue.phases.0=Checking", "key:f2 place=den", "worker:checked", "worker:begin",
      "worker:asks place=den queue.phases.0=NeedsCrop", "key:f3 place=board", fixture="batch",
      why="Somebody who went on to something else is not interrupted.")
board("re-crop-replace", "click:3 board.at=2", "click:recrop queue.phases.2=Checking queue.phases.3=Skipped", fixture="batch", rows=STRESS,
      why="A video that has a script is drafted through another crop, and only that one.")
board("re-crop-stopped", "click:5 board.at=4", "click:recrop queue.phases.4=Checking queue.phases.5=Stopped", fixture="batch")
board("ride", "click:ride ride=true", "wait:700 ride=true", "wait:3200 ride=true", "wait:3400 ride=false",
      fixture="ready", rows=MOTION)
board("scene", "click:scene:.3:.91 ride=true", "wait:500 ride=true", fixture="ready", rows=MOTION)
board("still", "click:ride ride=false", "key:g ride=false", fixture="ready")
board("batch.confirm", "click:3 board.at=2",
      "click:alike queue.phases% queue.phases.2=Skipped queue.phases.3=Skipped",
      fixture="batch", rows=DEFAULT + ("min",))
for i, phase in enumerate(["failed", "skipped", "stopped", "crop"]):
    now = "Waiting" if i == 3 else "Checking"
    confirm = ("click:alike queue.phases%", "click:4 board.at=3", "click:alike queue.phases%") if phase == "skipped" else ()
    board("batch." + phase, f"click:{2*i+1} board.at={2*i}",
          *confirm,
          f"click:alike queue.phases.{2*i}={now} queue.phases.{2*i+1}={now} queue.n=8", fixture="batch")

board("reaim-cancel", "click:reaim place=aim aim.again=true", "key:c", "key:d", "click:later place=board queue.phases.0=Ready",
      "click:reaim aim.shots=1 aim.yaw=0", fixture="ready.vr")
board("reaim-marker", "click:reaim", "key:c", "click:done place=board queue.phases.0=Ready",
      "click:reaim aim.shots=2", "key:right", "key:w", "click:done place=board queue.phases.0=Checking", fixture="ready.vr")

board("reaim-edited", "click:reaim place=aim aim.backup=true aim.fresh=true",
      "key:d", "click:later place=board queue.phases.0=Ready", fixture="ready.vr.edited", rows=STRESS)
for at, phase in [(1, "Failed"), (5, "Stopped")]:
    board("reaim-" + phase.lower(), f"click:{at} board.at={at-1}", "click:reaim place=aim aim.again=true", "key:d",
          f"click:later place=board queue.phases.{at-1}={phase}", "click:reaim aim.yaw=0", "key:d",
          f"click:done place=board queue.phases.{at-1}=Checking", fixture="batch.vr")
board("reaim-crop", "click:7 board.at=6", "click:reaim place=aim aim.again=true", "key:d",
      "click:later place=board queue.phases.6=NeedsCrop", "click:reaim aim.yaw=0", "key:c",
      "click:done place=board queue.phases.6=NeedsCrop", "click:reaim", "key:d",
      "click:done place=board queue.phases.6=Waiting", fixture="batch.vr", rows=STRESS)
