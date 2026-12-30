"""Video browser, contextual actions, GPUI IME, clipboard and file drops."""
from spec import ALL, DEFAULT, MINIMUM, MOTION, STRESS, case


def den(name, *steps, fixture="small", **kw):
    case("den." + name, fixture, *steps, **kw)


den("empty", "key:down den.at=0", "click:every den.picked=0", "click:start queue.n=0 den.said^",
    fixture="empty", start="den.rows=0", rows=STRESS)
den("select", "click:1 den.at=1 den.picked=0", "double:1 den.picked=1", "ctrl:3 den.at=3 den.picked=2",
    "shift:5 den.picked=4", "key:escape den.picked=0")
den("check", "click:pick-1 den.at=1 den.picked=1", "shift:pick-4 den.at=4 den.picked=4",
    "click:pick-1 den.picked=3", "click:every den.picked=6", "click:every den.picked=0")
den("toggle", "key:enter den.picked=1", "key:right den.picked=0", "key:up den.at=0",
    "key:end den.at=5", "key:space den.at=5 den.picked=1")
den("protected", "click:pick-2 den.picked=1", "click:start queue.n=0 place=den den.picked=1",
    "key:ctrl-enter queue.n=0 den.picked=1", "click:overwrite den.overwrite=true",
    "click:start queue.n=1 queue.opts.overwrite=true den.overwrite=false place=board")
den("cli-force", "click:pick-2 den.overwrite=true", "click:start queue.n=1 queue.opts.overwrite=true",
    "key:f2 den.overwrite=true", fixture="force")
den("cli-crop", "click:cropedit den.edit=false", "key:space", "click:start queue.opts.autocrop=false queue.opts.crop_edit=false",
    fixture="nocrop.noedit", start="den.crop=false den.edit=false")
den("batch", "click:every den.picked=6", "click:start queue.n=3 den.picked=0 queue.opts.overwrite=false")
den("repeats", "key:space", "hold:s place=den queue.n=0 den.picked=1")
den("unchecked", "click:start queue.n=0 den.said^", "key:s queue.n=0 place=den")
den("vr", "click:vr den.vr=1 den.picked=1", "click:vr den.vr=0 den.picked=1", "key:b", "click:start queue.opts.vr=true")
den("options", "click:cropedit den.edit=false", "click:autocrop den.crop=false", "click:cropedit den.edit=false",
    "click:autocrop den.crop=true", "click:cropedit den.edit=true")
den("model", "click:model", "click:model-1 den.model=Birch", "click:model", "click:model-0 den.model=Atlas", "click:model", "click:model-1",
    "click:autocrop", "key:space", "click:start queue.opts.model=Birch queue.opts.autocrop=false")
den("scroll.models", "click:model aligned.picker=true aligned.first_page=true",
    "wheel:model-list:.5:.5:-400 den.model=Atlas aligned.last_page=true",
    "click:model-11 den.model=Cedar-11", fixture="small.models", rows=ALL,
    why="Reach and choose the last model when the list is taller than the popup.")
den("model.outside", "click:model aligned.picker=true", "click:every den.picked=6 den.model=Atlas",
    "click:model aligned.picker=true", "click:model-1 den.model=Birch", rows=ALL)
den("favorite", "click:model", "click:favorite-1 settings.favorite=Birch den.model=Atlas",
    "click:favorite-0 settings.favorite=Atlas den.model=Atlas", "click:favorite-0 settings.favorite=null den.model=Atlas",
    "click:favorite-1", "key:escape den.model=Atlas", "click:model", "click:model-0 settings.favorite=Birch den.model=Atlas",
    "key:space", "click:start queue.opts.model=Atlas settings.favorite=Birch")
den("custom", "click:house queue.house=true", fixture="custom", start="queue.house=false")
den("disk", "key:space den.picked=1", "click:space root.files=true", "key:escape den.focus=true", fixture="short", rows=STRESS)
den("basket", "key:space den.picked=1", "key:left den.folder=Demo den.picked=1",
    "key:b den.vr=0 den.picked=1", "key:right den.folder=Shelf den.picked=1")
den("tray", "click:tray den.tray=true den.held=0 settings.tray=true", "click:pick-0 den.held=2", "click:pick-2 den.held=3",
    "click:held-2 den.at=2 den.picked=2", "click:drop-2 den.picked=1 den.held=2 den.at=2", "key:down den.at=3",
    "key:p den.tray=false settings.tray=false den.picked=1", "key:p den.tray=true den.held=2", rows=ALL)
den("tray.folders", "key:p", "click:pick-2", "click:0 den.folder=Archive", "click:pick-1 den.picked=2 den.held=4",
    "click:held-1 den.folder=Shelf den.at=2", "click:held-3 den.folder=Archive den.at=1", "click:held-0 den.folder=Shelf den.picked=2",
    "click:drop-2 den.picked=1 den.held=2 den.folder=Shelf den.gone=true", "click:undo den.picked=2 den.held=4 den.gone=false",
    "click:start queue.n=2 den.picked=0 den.gone=false", fixture="folders.shelves",
    why="Reach every picked video from any folder, drop one folder of them and have it back.")
den("tray.clear", "key:p", "key:a den.picked=6 den.held=7", "click:unpick den.picked=0 den.held=0 den.gone=true",
    "click:undo den.picked=6", "key:escape den.picked=0 den.gone=true", "wait:7900 den.gone=true", "wait:200 den.gone=false",
    "key:ctrl-z den.picked=0")
den("tray.queued", "click:pick-0", "click:pick-1", "click:start queue.n=2", "key:f2 den.picked=0", "key:p",
    "click:pick-0 den.queued=1", "key:s queue.n=2 place=den den.picked=1", "click:pick-3 den.queued=1",
    "click:start queue.n=3 place=board den.picked=0",
    why="A video the queue has already is not counted, and Start with nothing new stays here.")
den("tray.done", "click:pick-0", "click:start queue.n=1", "key:f2", "key:p", "click:pick-0 den.queued=1",
    "worker:checked queue.phases.0=Waiting den.queued=1", "worker:begin queue.phases.0=Working den.queued=1",
    "worker:complete queue.phases.0=Ready", "wait:300 den.queued=0 den.picked=1 den.old=1",
    "key:s queue.n=1 place=den den.picked=1",
    why="A picked video whose draft is done has a script, and is not drafted again unasked.")
den("tray.vr", "key:p", "click:vr den.vr=1 den.picked=1", "click:drop-1 den.vr=0", "click:vr den.vr=1 den.picked=1",
    "key:escape den.vr=0 den.picked=0", "click:undo den.vr=1 den.picked=1", "key:space den.vr=0 den.picked=0",
    "key:up", "click:vr den.vr=1", "key:a den.picked=6 den.vr=1", "key:a den.picked=0 den.vr=0",
    why="The VR mark of a video goes with its pick, and comes back with it.")
# Only Windows has a Drives button before the tray.
for name, display, tabs in [("tray.keys", "desk", 11), ("tray.keys.linux", "linux", 10)]:
    den(name, "click:pick-2", "click:0 den.folder=Archive", "click:pick-1 den.held=0", "key:p den.held=4 den.tray_focus=false",
        f"key:tab:{tabs} den.tray_focus=true den.at=1", "key:down den.tray_at=1 den.at=1", "key:enter den.folder=Shelf den.at=2 den.tray_focus=true",
        "key:end den.tray_at=3", "key:enter den.folder=Archive den.at=1", "key:delete den.picked=1 den.held=2 den.tray_at=1",
        "key:home den.tray_at=0", "key:pagedown den.tray_at=1", "key:pageup den.tray_at=0", "key:delete den.picked=0 den.gone=true den.held=0",
        "key:ctrl-z den.picked=1", "key:escape den.focus=true den.picked=1", "key:down den.at=2",
        f"key:tab:{tabs} den.tray_focus=true", "key:p den.tray=false den.focus=true", fixture="folders.shelves", rows=(display,),
        why="One Tab stop holds the picks: arrows walk them, Enter goes there, Del takes one off, Escape leaves.")
den("tray.away", "click:pick-3 den.picked=1", "click:0 den.folder=Archive", "click:away den.tray=true den.held=2", fixture="folders.shelves")
den("tray.filter", "key:p", "click:pick-2", "key:ctrl-f", "text:04 den.rows=1", 'click:held-1 den.filter.text="" den.rows=6 den.at=2')
den("tray.large", "key:p", "key:a den.held=2049", "wheel:tray-box:.5:.6:-640 den.scroll=0 den.tray_scroll<0", "click:unpick den.held=0",
    fixture="large.long", rows=ALL)
den("tray.reopen", "key:p settings.tray=true", "key:ctrl-q closed=true", "reopen den.tray=true", fixture="reopen", rows=("desk",))
den("folder", "click:0 den.folder=Archive den.rows=0", "click:crumb-2 den.folder=Shelf den.rows=8",
    "click:crumb-1 den.folder=Demo", "click:0 den.folder=Shelf", fixture="folders")
den("folder.check", "click:pick-3 den.picked=1", "click:pick-0 den.folder=Shelf den.at=0 den.picked=7 den.old=3",
    "click:pick-1 den.picked=13 den.old=6", "click:tray den.held=16", "click:pick-0 den.picked=7 den.held=9",
    "key:ctrl-z den.picked=13", "click:start queue.n=7 den.picked=0", fixture="folders.shelves.siblings", rows=ALL,
    why="Pick two sibling folders and a file, undo a folder removal, and keep existing scripts protected.")
den("folder.partial", "key:space den.at=1 den.picked=6 den.folder=Shelf", "click:0 den.folder=Archive",
    "click:pick-0 den.picked=5", "key:left den.folder=Shelf den.at=0", "click:pick-0 den.picked=6",
    "key:enter den.folder=Archive", "key:b den.vr=1", "key:left", "click:pick-0 den.picked=0 den.vr=0",
    "key:ctrl-z den.picked=6 den.vr=1", fixture="folders.shelves", rows=ALL,
    why="A partial folder selects the remaining videos. Clearing and undo also carry the VR marks.")
den("folder.direct", "click:pick-0 den.picked=6", "key:left den.folder=Demo", "click:pick-0 den.picked=12",
    "click:pick-0 den.picked=6", "key:right den.folder=Shelf", "click:every den.picked=12",
    "click:every den.picked=6", "click:pick-0 den.picked=0", fixture="folders.shelves",
    why="Parent and nested folder picks are independent. The header only selects visible videos.")
den("folder.empty", "click:pick-2 den.picked=1", "click:pick-0 den.said^ den.picked=1 den.folder=Shelf",
    "click:pick-1 den.said@Synthetic den.picked=1 den.folder=Shelf den.error=null", fixture="folders")
den("folder.wait", "click:pick-3", "click:pick-0 den.picking=1", "key:s queue.n=0 place=den",
    "click:pick-1 den.picking=1 den.picked=7", "click:1 den.folder=Clips",
    "wait:4100 den.picking=0 den.picked=13 den.folder=Clips", fixture="folders.shelves.siblings.slowpick")
den("folder.filter", "key:ctrl-f", "text:Arch den.rows=1", "click:pick-0 den.picked=6 den.rows=1 den.folder=Shelf",
    "click:tray", "click:drop-1 den.picked=5 den.said=null", "click:pick-0 den.picked=6",
    "click:0 den.folder=Archive den.rows=6", fixture="folders.shelves")
den("folder.cancel", "click:pick-0 den.picking=1", "click:pick-0 den.picking=0", "click:pick-0 den.picking=1",
    "key:escape den.picking=0", "wait:4100 den.picked=0", fixture="folders.shelves.slowpick")
den("unavailable", "click:1 den.error^ den.rows=0", "key:left den.folder=Shelf den.rows=8 den.error=null", fixture="folders")
den("drives", "click:drives den.folder=null den.rows=1", "click:0 den.folder=Demo", "click:0 den.folder=Shelf",
    "click:crumb-2 den.folder=Shelf", rows=("desk",))
den("ancestor", "click:crumb-0 den.folder=null", "key:left den.folder=null", rows=("desk",))
den("large", "wheel:2:.4:.6:-640 den.scroll<0", "key:end den.at=2047", "key:pagedown den.at=2047",
    "key:home den.at=0", "key:a den.picked=2048", "key:ctrl-a den.picked=0",
    fixture="large.long", start="den.rows=2048", rows=ALL)
den("old", "click:4 den.at=4", "click:5 den.at=5", "click:pick-5 den.picked=1",
    "click:overwrite den.overwrite=true", "click:overwrite den.overwrite=false")
den("long", "hover:0", "click:pick-0 den.picked=1", "key:f5 den.rows=6 den.picked=1",
    fixture="long", rows=STRESS)
den("rider", "click:2 den.at=2", "wait:600 den.at=2", "click:scene:.3:.93 ride=true", "wait:1200 ride=true",
    "wait:6000 ride=false", rows=MOTION)
den("fetch.works", "wait:200 busy=false moon=1", "key:l", "key:enter den.fetch=true", "wait:300 busy=true moon<1", *["wait:90"] * 6, "wait:90 toil=Haul",
    fixture="url", why="The goblin works while a link is downloaded.")
den("press", "press:link den.linking=false", "release:link:1.75:.5 den.linking=false", "click:link den.linking=true",
    "click:link-no den.linking=false")
for action, target, result in [
    ("play", "2", "calls@open"), ("reveal", "2", "calls@reveal"), ("copy", "2", "clip@sample-02"),
    ("copy", "0", "clip@Archive"), ("reveal", "0", "calls@reveal"),
    ("refresh", "root:.25:.57", "den.turns>"), ("copy", "root:.25:.57", "clip@Shelf"),
    ("reveal", "root:.25:.57", "calls@reveal")
]:
    where = {"0": "folder", "2": "video"}.get(target, "blank")
    den(f"menu.{where}.{action}", f"right:{target} den.menu=true", f"click:menu-{action} den.menu=false {result}",
        fixture="folders" if target == "0" else "small")
den("menu.escape", "key:space den.picked=1", "right:4 den.menu=true den.at=4", "key:escape den.menu=false den.picked=1")
den("menu.outside", "right:4 den.menu=true", "press:0:.08:.4 den.menu=false", "release:0:.08:.4 den.menu=false")
den("picker", "click:files calls@picker den.picked=1 den.at=1")
den("picker.cancel", "click:files calls@picker den.picked=0", fixture="cancel")
for kind, expected in [("video", "den.picked=1 den.at=3 calls#2 calls.1=gather"), ("folder", "den.picked=5 den.at=0"),
                       ("invalid", "den.picked=0 den.said^"), ("cancel", "den.picked=0 den.said=null calls%")]:
    den(f"drop.{kind}", f"drop:{kind} {expected}")
    den(f"drop.edge.{kind}", f"drop:{kind}:.02:.98 {expected}")
den("drop.board", "drop:video place=den den.picked=1 queue.n=9", fixture="mixed")
den("drop.duplicate", "drop:video:.02:.98 den.picked=1 calls#2 calls.1=gather",
    "drop:video:.02:.98 den.picked=1 calls#3 calls.2=gather")
den("drop.edge.board", "drop:video:.02:.98 place=den den.picked=1 queue.n=9", fixture="mixed")
rejected = "den.fetch=false den.said^ den.linking=true den.link.focus=true den.link.text% calls%"
den("bad-url", "click:link", "text:invalid den.link.text=invalid", "click:link-go " + rejected + " calls#1",
    "key:enter " + rejected, "key:escape den.linking=false den.focus=true den.fetch=false calls#1")
den("link-cancel", "key:l den.linking=true", "key:escape den.linking=false den.fetch=false den.focus=true", fixture="url")
den("link-folder", "click:drives", "key:l den.link.text=https://example.invalid/lab", "key:enter " + rejected,
    "click:link-go " + rejected, fixture="url", rows=("desk",))
den("link-empty", 'key:l den.linking=true den.link.text=""', "key:enter " + rejected)
submitted = 'den.linking=false den.link.text="" den.focus=true'
for name, finish in [("clear", "click:clear"), ("escape", "key:escape")]:
    den(f"fetch.{name}", "click:link", "click:link-go den.fetch=true den.pct=42 " + submitted, "wait:100 den.fetch=true",
        finish + " den.fetch=false den.said@cancelled den.picked=0", fixture="url")
den("fetch.error", "key:ctrl-v", "key:enter calls@download den.link.focus=false den.fetch=false den.said@offline",
    fixture="url.offline")
den("fetch.notool", "key:l", "key:enter calls@download den.fetch=false den.linking=true den.link.text=https://example.invalid/lab den.said@PATH",
    "click:link-no den.linking=false", fixture="url.notool")
den("fetch.complete", "key:l", "key:enter calls@download den.fetch=false den.picked=1 den.at=1 " + submitted,
    fixture="url.downloaded")
den("fetch.queue", "key:l den.link.text@/1 den.link.text@/3", "key:enter den.fetch=true den.waiting=2 calls#2 " + submitted,
    "key:l", "key:ctrl-a", "text:https://example.invalid/4", "key:enter den.waiting=3",
    "key:l", "key:ctrl-a", "text:https://example.invalid/2", "key:enter den.waiting=3 den.linking=false",
    "key:l", "key:home", "text:no", "click:link-go den.waiting=3 den.linking=true den.said^",
    "click:link-no", "click:clear den.fetch=true den.waiting=2 calls#3", "key:escape den.waiting=1 calls#4",
    "click:clear-all den.fetch=false den.waiting=0 den.said^ den.picked=0 calls#4", fixture="several", rows=STRESS)
den("fetch.queue.complete", "key:down:3 den.at=3", "key:l", "key:enter", "wait:900 den.fetch=false den.waiting=0 den.said@videos den.at=3 den.picked=1",
    fixture="several.downloaded")
den("fetch.queue.error", "key:l", "key:enter", "wait:900 den.fetch=false den.waiting=0 den.said@offline den.said@/3 den.picked=0",
    fixture="several.offline")
den("fetch.queue.notool", "key:l", "key:enter den.fetch=false den.waiting=0 den.linking=true den.link.text@/1 den.link.text@/3 den.said@PATH",
    fixture="several.notool")

den("scroll.about", "click:pick-2 den.at=2 den.picked=1",
    "wheel:about:.3:.5:-400 den.at=2 den.picked=1 den.vr=0",
    "click:vr den.vr=1 den.picked=1", "wheel:about:.3:.5:400 den.at=2 den.vr=1",
    fixture="short", rows=MINIMUM,
    why="Scroll the scripted video details, reach VR and preserve the selection on return.")
den("scroll.options", "click:every den.picked=6",
    "wheel:options:.5:.5:-400 den.picked=6 queue.house=false",
    "click:model", "click:model-1 den.model=Birch", "wheel:options:.5:.5:400 den.model=Birch",
    "click:house queue.house=true den.model=Birch den.picked=6",
    fixture="custom.short", rows=MINIMUM,
    why="Reach the last model and return to reset the carried style without losing picks or model.")


def line(name, *steps, fixture="small", **kw):
    case("input." + name, fixture, *steps, **kw)


line("filter", "click:line den.filter.focus=true", "text:SaMpLe-02 den.rows=1", "key:enter den.focus=true den.rows=1",
     "key:ctrl-f", 'key:escape den.focus=true den.filter.text="" den.rows=6')
line("hidden", "key:space den.picked=1", "key:ctrl-f", "text:03 den.rows=1 den.picked=1",
     "key:enter", "click:every den.picked=2", "click:every den.picked=1")
line("no-match", "key:/", "text:none den.rows=0", "key:down den.at=0", "key:enter den.focus=true", "key:space den.picked=0")
line("arrows", "key:ctrl-f", "key:down den.at=1", "key:pagedown den.at=16", "key:up den.at=15", "key:pageup den.at=0",
     fixture="large")
line("hotkeys", "key:ctrl-f", "key:h cover=false", "key:s queue.n=0", "key:space den.picked=0", "key:b den.vr=0",
     'key:l den.linking=false den.filter.text=""', "key:f3 place=board", "key:f2 den.focus=true")
line("altgr", "key:ctrl-f", "text:abc den.filter.end=3", "key:altgr-a den.filter.start=3", "key:altgr-v den.filter.text=abc",
     "key:altgr-x den.filter.text=abc", "key:altgr-/ den.filter.focus=true")
line("undo", "key:space den.picked=1", "key:escape den.picked=0 den.gone=true", "key:ctrl-f", "key:ctrl-z den.picked=0 den.gone=true",
     "key:escape den.focus=true", "key:ctrl-z den.picked=1")
line("clipboard", "key:ctrl-f", "key:ctrl-v den.filter.text=sample-02 den.rows=1", "key:ctrl-a den.filter.start=0 den.filter.end=9",
     "key:ctrl-c clip=sample-02 calls@copy", 'key:ctrl-x den.filter.text="" den.rows=6', "key:ctrl-v den.filter.text=sample-02",
     fixture="text")
line("newlines", "key:ctrl-f", "key:ctrl-v den.filter.text@red den.filter.text@blue den.filter.end=9", fixture="multi")
line("empty-clip", "key:ctrl-f", "key:ctrl-v den.filter.start=0 clip=null", "key:ctrl-c calls#1",
     "key:ctrl-x calls#1", "key:delete den.rows=6", "key:backspace den.filter.end=0")
line("selection", "key:ctrl-f", "text:abcdef den.filter.start=6", "key:home den.filter.start=0", "key:right:2 den.filter.start=2",
     "key:shift-end den.filter.start=2 den.filter.end=6", "key:left den.filter.end=2", "key:shift-home den.filter.start=0 den.filter.end=2",
     "key:right den.filter.start=2 den.filter.end=2", "key:shift-right:2 den.filter.end=4",
     "key:shift-left den.filter.end=3", "text:X den.filter.text=abXdef", "key:delete den.filter.text=abXef",
     "key:backspace den.filter.text=abef", "key:end den.filter.start=4")
line("unicode", "key:ctrl-f", "text:字🌱z den.filter.end=8", "key:left den.filter.end=7", "key:backspace den.filter.text=字z",
     "key:home", "key:delete den.filter.text=z", "key:ctrl-a", 'key:backspace den.filter.text=""')
line("ime", "key:ctrl-f", "compose:zh den.filter.marked=true", "compose:中 den.filter.marked=true den.filter.text=中",
     "unmark den.filter.marked=false", "text:国 den.filter.text=中国", "key:escape den.rows=6",
     rows=STRESS)
line("drag", "click:line", "text:abcdefghijklmn", "press:line:.01 den.filter.drag=true", "drag:line:.32 den.filter.end>",
     "release:line:.45 den.filter.drag=false", "key:ctrl-c clip^", "shift:line:.02 den.filter.start<4")
line("outside", "key:ctrl-f", "text:abcdefghijklmn", "press:line:.01 den.filter.drag=true", "drag:line:.35 den.filter.end>",
     "release:line:1.4 den.filter.drag=false den.filter.start% den.filter.end%",
     "press:about:.1:.2 den.filter.drag=false den.filter.start% den.filter.end%",
     "drag:line:.17 den.filter.drag=false den.filter.start% den.filter.end%",
     "release:line:.17 den.filter.drag=false den.filter.start% den.filter.end%")
line("long", "key:ctrl-f", "text:" + "abcdef" * 20 + " den.filter.end=120 den.filter.scroll>0",
     "click:line:.5 den.filter.start>80 den.filter.end<120",
     "key:home den.filter.start=0 den.filter.scroll=0", "key:end den.filter.end=120 den.filter.scroll>0",
     "key:shift-home den.filter.start=0 den.filter.end=120 den.filter.scroll=0", rows=STRESS)
line("link", "click:link den.link.focus=true", "text:sample den.link.text=sample", "key:ctrl-a", "key:ctrl-x clip=sample",
     'key:ctrl-v den.link.text=sample', "key:escape den.linking=false den.focus=true")
