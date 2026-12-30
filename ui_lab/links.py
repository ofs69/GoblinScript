"""Independent event-to-scenario crosswalk. Each field follows source order
within a method. Shared registrations can require more than one example."""
from styling import NUMBERS, PICKS

CLICKS = {
    "aim.render": "aim.film aim.clips aim.clips aim.preview aim.exact aim.hidden aim.edit-shots aim.range aim.range aim.range aim.proof aim.skip aim.later-shots",
    "bench.transport": "bench.paused-step bench.preview bench.paused-step bench.layout bench.layout",
    "bench.tracker": "bench.tracker",
    "bench.rack": "knobs.reset compare.apply compare.apply compare.discard compare.apply bench.scripts compare.toggle compare.discard compare.pin compare.file compare.swap compare.diff compare.diff",
    "bench.knob": "knobs.open.intensity knobs.intensity knobs.intensity",
    "bench.head": "bench.scripts bench.scripts",
    "board.card": "board.free board.stop.working board.re-crop board.trust board.batch.failed board.reaim-cancel board.open.aim",
    "board.head": "board.undo board.next board.hold",
    "board.counts": "board.count board.storage board.clear",
    "board.row": "board.inline.crop board.double.crop",
    "board.render": "board.empty board.scene",
    "chrome.controls": "windows.chrome.close",
    "crop.render": "crop.layout crop.playback crop.layout crop.edit-shots crop.edit-shots crop.layout crop.jump crop.restore-cut crop.restore crop.restore crop.restore crop.rest crop.again",
    "den.offers": "den.menu.video.reveal den.menu.video.play den.menu.video.copy den.menu.blank.refresh",
    "den.tray": "den.tray.clear den.tray.folders den.tray.folders",
    "den.render": "den.drives den.folder den.tray den.picker den.press den.check den.select den.check den.vr den.protected den.custom den.tray.away den.options den.options den.disk den.batch den.fetch.clear den.press den.tray.clear den.fetch.clear den.fetch.queue den.rider",
    "mod.draft_actions": "board.reaim-cancel crop.accept",
    "mod.cover_sign": "root.cover",
    "mod.menu_card": "files.close root.escape root.escape root.sound root.settings",
    "mod.help_card": "root.help-outside root.help-outside root.settings",
    "mod.files_card": "files.broken.one files.breakdown files.close files.close files.empty files.folder",
    "mod.leaving_card": "root.stay.stay root.quit",
    "mod.render": "root.tabs root.tabs root.tabs root.escape startup.retry startup.skip",
    "model.field": "den.model den.favorite bench.model",
    "skin.choice": "root.translate",
}
TIPS = {
    "aim.render": "aim.clip- aim.clip+ aim.burst aim.split aim.join aim.undo aim.in aim.out aim.clear aim.proof aim.notvr",
    "bench.transport": "bench.prev bench.play bench.next bench.speed bench.points",
    "bench.rack": "compare.passage-0 compare.unpassage-0 compare.discard compare.apply bench.onward bench.versus compare.here compare.keep compare.swap compare.diff- compare.diff+",
    "bench.named": "knobs.k-model",
    "bench.knob": "knobs.k-intensity knobs.k-maxspeed",
    "board.card": "board.free board.details board.recrop",
    "board.head": "board.next board.hold",
    "board.counts": "board.kind-0 board.files board.clear",
    "board.row": "board.sign-0 board.speed-2",
    "model.field": "den.favorite-1 den.model-1",
    "crop.render": "crop.shot- crop.shot+ crop.split crop.undo crop.goblin crop.locked crop.join crop.rest",
    "den.render": "den.tray den.files den.link den.pick-0 den.every den.vr den.overwrite den.autocrop den.cropedit den.start den.undo",
    "den.tray": "den.unpick den.held-0 den.held-1",
    "mod.cover_sign": "root.cover",
    "mod.files_card": "files.tooltip",
    "mod.render": "root.board",
}
OTHER = {
    "model.field.on_children_prepainted": "den.scroll.models",
    "model.field.on_key_down": "knobs.focus",
    "model.field.on_mouse_down_out": "den.model.outside",
    "aim.render.on_key_down": "aim.focus",
    "aim.render.surface": "aim.hfov aim.turn aim.scrub aim.pano",
    "bench.gauge.surface": "bench.gauge",
    "bench.knob.block_mouse_except_scroll": "knobs.disabled.depth",
    "bench.rack.block_mouse_except_scroll": "bench.loading",
    "bench.knob.on_key_down": "knobs.focus",
    "bench.knob.surface": "knobs.undo",
    "bench.render.surface": "bench.strip.vertex bench.overview",
    "chrome.grip.on_mouse_down": "windows.chrome.grip windows.chrome.context",
    "chrome.grip.on_mouse_up": "windows.chrome.grip",
    "chrome.grip.on_mouse_move": "windows.chrome.grip",
    "chrome.edges.on_mouse_down": "windows.edge.top",
    "chrome.render.on_key_down": "windows.cli.bench.focus",
    "chrome.grip.window_control_area": "windows.chrome.grip",
    "chrome.controls.window_control_area": "windows.chrome.maximise",
    "crop.render.surface": "crop.picture.move crop.scrub",
    "den.tray.on_key_down": "den.tray.keys",
    "den.offers.on_mouse_down_out": "den.menu.outside",
    "den.render.on_mouse_down": "den.menu.video.copy den.menu.blank.copy",
    "input.render.on_key_down": "input.selection",
    "input.render.on_mouse_down": "input.drag",
    "input.render.on_mouse_move": "input.drag",
    "input.render.on_mouse_up": "input.drag",
    "input.render.on_mouse_up_out": "input.outside",
    "mod.frame.capture_any_mouse_down": "root.focus-key",
    "mod.frame.on_key_down": "bench.repeat",
    "mod.new.on_window_should_close": "root.close-active",
    "mod.ask.on_window_should_close": "windows.close.crop",
    "mod.render.on_key_down": "root.key.cycle",
    "mod.render.capture_any_mouse_down": "root.tabs",
    "mod.render.on_mouse_move": "startup.first",
    "mod.render.capture_key_down": "startup.type",
    "mod.render.on_drop": "den.drop.video",
    "skin.reach.on_mouse_down": "den.press",
    "skin.choice.on_key_down": "root.menu-focus",
    "stage.stage.on_mouse_event": "startup.watch",
    "surface.surface.on_mouse_event": "bench.strip.hit bench.strip.middle bench.strip.vertex bench.strip.wheel",
}

# Controls produced dynamically by loops must appear in real input paths.
# These lists are intentionally independent of the cases in each screen file.
CHOICES = {
    "root": {"lang": 2, "audio": 3, "volume": 3, "zoom": 6, "opening": 2, "animation": 2},
    "files": {"keep": 5},
    "den": {"model": 2},
    "bench": {"model": 2, "rate": 4},
    "compare": {"rival": 3},
    "aim": {"layout": 3, "proj": 3},
    "knobs": {k: len(v) for k, v in PICKS.items()},
}
POINTER = {
    "root": "den board bench cover menu keys shut stay leave behind help help-behind track",
    "startup": "rouse splash",
    "files": "files files-behind files-card folder shut go-1 go-2 @root.files.queue @root.files.recent @root.files.broken @root.files.done go-0-0000000000000001 go-1-0000000000000003 go-2-0000000000000002 lots",
    "den": "tray tray-box unpick undo away held-1 drop-2 every drives crumb-0 crumb-1 crumb-2 0 pick-2 vr overwrite files link link-go link-no clear clear-all space house start autocrop cropedit menu-play menu-copy menu-refresh menu-reveal scene",
    "input": "line",
    "board": "den hold next undo do do-3 do-4 3 trust alike files clear log reveal recrop reaim details free ride stop remove scene card kind-0 kind-1 kind-2 kind-3 kind-4 kind-5",
    "bench": "play prev next crop points loud script- script+ onward 10 strip overview gauge",
    "compare": "keep versus swap here diff- diff+ discard apply passage-0 unpassage-0 rival-file",
    "knobs": "k-intensity k-depth k-stillness k-cutsmooth k-filler reset rack",
    "aim": "clip- clip+ burst in out clear proof split join undo later notvr done lens hfov vfov roll panorama viewport scrub",
    "crop": "shot- shot+ loop 1 2 play split join undo goblin shape auto all autoall rest later done scrub picture",
    "windows": "grip maximise minimise close",
}
for surface, choices in CHOICES.items():
    for k, count in choices.items():
        POINTER[surface] += "".join(f" {k}-{i}" for i in range(count))
for k in NUMBERS:
    POINTER["knobs"] += f" {k}-less {k}-more {k}-slide"
for i in range(8):
    POINTER["aim"] += f" cell-{i}"


def mapping():
    result = {k + ".on_click": v.split() for k, v in CLICKS.items()}
    for key, names in TIPS.items():
        refs = []
        for name in names.split():
            if name[-1] in "+-":
                name = name[:-1] + (".plus" if name[-1] == "+" else ".minus")
            refs.append(name.replace(".", ".tip.", 1) if name != "files.tooltip" else name)
        result[key + ".tooltip"] = refs
    result.update({k: v.split() for k, v in OTHER.items()})
    return result
