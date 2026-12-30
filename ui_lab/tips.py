"""Hover dwell with an actual GPUI Tip. The immediate frame also covers the hot state."""
from spec import DEFAULT, STRESS, case
from styling import NUMBERS, PICKS


def tips(screen, fixture, selectors, *prepare, rows=DEFAULT):
    for selector in selectors.split():
        name = selector.replace("+", ".plus")
        if name.endswith("-"):
            name = name[:-1] + ".minus"
        case(f"{screen}.tip.{name}", fixture, *prepare, "hover:" + selector, "wait:900 tooltip^",
             rows=rows, why=f"Show the tooltip for {selector} after the hover delay.")


tips("root", "small", "den board bench cover")
case("root.tooltip-dismiss", "small", "hover:link", "wait:900 tooltip^", "hover:line tooltip=null",
     rows=STRESS)
tips("den", "small", "files link every vr autocrop cropedit start tray")
tips("den", "folders.shelves", "pick-0")
tips("den", "small", "favorite-1 model-1", "click:model")
tips("den", "small", "unpick held-0 held-1", "key:p", "click:pick-0")
tips("den", "small", "undo", "click:pick-0", "key:escape")
tips("den", "small", "overwrite", "click:pick-2")
tips("board", "mixed", "next hold clear stop reveal remove")
tips("board", "mixed", "details", "click:3")
tips("board", "mixed", "log", "click:8")
tips("board", "ready.storage", "files ride free recrop")
case("board.tip.recrop-replace", "mixed", "click:7", "hover:recrop", "wait:900 tooltip^", why="Show what changing the crop of a video with a script costs.")
tips("board", "mixed", " ".join(f"kind-{i}" for i in range(6)))
tips("board", "mixed", " ".join(f"sign-{i}" for i in range(9)))
tips("board", "mixed", "speed-2")
tips("crop", "crop", "shot- shot+ goblin rest")
tips("crop", "crop", "split join undo", "click:play", "click:scrub:.25", "key:c", "key:right")
case("crop.tip.locked", "crop.locked", "click:play", "click:1", "hover:join", "wait:900 tooltip^")
tips("aim", "aim", "burst in out proof notvr")
tips("aim", "aim", "split join undo", "key:c", "key:right")
tips("aim", "aim", "clear", "key:i")
tips("aim", "standalone.aim", "clip- clip+")
tips("bench", "bench.points", "prev play next speed travel points onward versus")
tips("bench", "bench.points.fine", "near", "click:maxspeed-slide:.10")
tips("compare", "bench.versus", "here keep swap diff- diff+", "key:v")
tips("compare", "bench.versus", "apply discard", "key:u")
tips("compare", "bench.versus", "passage-0 unpassage-0", "key:u", "key:enter")
tips("knobs", "bench.fine", " ".join("k-" + k for k in ["model", *NUMBERS, *PICKS]))
