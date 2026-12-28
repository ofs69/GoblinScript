"""Declarative test vocabulary. Only GoblinScript executes inputs and captures pixels."""
import json
import re
from functools import cache
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / ".ui-lab"
WORK = ROOT / "target" / "ui-lab"
SOURCE = ROOT / "src/gui"
SEED = 4781
MATRIX = []
for name, width, height, scale, zoom, lang, motion, renderer in [
    ["desk", 1440, 900, 1, 1, "en-US", False, "d3d11"],
    ["min", 960, 640, 1, 1, "zh-CN", False, "d3d11"],
    ["laptop", 1280, 720, 1, None, "en-US", True, "d3d11"],
    ["hd", 1920, 1080, 1, 1.25, "zh-CN", True, "d3d11"],
    ["wide", 1920, 1200, 1, 1.5, "en-US", True, "d3d11"],
    ["qhd", 2560, 1440, 1, 1.75, "zh-CN", False, "d3d11"],
    ["studio", 2560, 1440, 1, 2, "en-US", False, "d3d11"],
    ["large", 3200, 1800, 1, 2.5, "zh-CN", True, "wgpu"],
    ["uhd", 3840, 2160, 1, 3, "en-US", True, "wgpu"],
    ["dpi125", 1280, 800, 1.25, 1, "zh-CN", True, "wgpu"],
    ["dpi150", 1440, 900, 1.5, 1.25, "en-US", False, "wgpu"],
    ["dpi200", 1200, 800, 2, 1.25, "zh-CN", False, "wgpu"],
    ["motion", 1440, 900, 1, 1, "en-US", True, "d3d11"],
    ["portable", 1440, 900, 1, 1, "en-US", False, "wgpu"],
]:
    MATRIX.append(dict(id=name, os="windows", width=width, height=height,
                       scale=scale, zoom=zoom, lang=lang, motion=motion, renderer=renderer))
for linux, win in [("linux", "desk"), ("linux-min", "min"), ("linux-dpi", "dpi150"),
                   ("linux-motion", "motion"), ("linux-uhd", "uhd")]:
    MATRIX.append(dict(next(d for d in MATRIX if d["id"] == win),
                       id=linux, os="linux", renderer="wgpu"))

ALL = tuple(d["id"] for d in MATRIX)
DEFAULT = ("desk", "linux")
MINIMUM = ("min", "linux-min")
MOTION = ("motion", "linux-motion")
STRESS = ("desk", "linux", "min", "linux-min", "dpi150", "linux-dpi", "uhd", "linux-uhd")
CASES = []
BINDINGS = {}


def literal(v):
    try:
        return json.loads(v)
    except ValueError:
        return v


def checks(expression):
    """Terms are path, operator and a JSON scalar or bare word. A bare comparison
    uses the previous observation. We never infer expected values from a run."""
    terms = []
    for token in expression.split():
        name, op, rhs = re.fullmatch(r"([\w.]+)(!=|>=|<=|[=<>~^@#%])(.*)", token).groups()
        op = {"~": "changed", "%": "same", "^": "set", "#": "len", "@": "contains"}.get(op, op)
        terms.append([name, op, literal(rhs) if rhs else None])
    return terms


@cache
def scenarios():
    """Load the regression declarations without scanning application sources."""
    import bindings, browser, editor, framing, navigation, queue_cases, styling, tips
    return CASES + navigation.sampled({c["id"]: c for c in CASES})


def initial(fixture):
    for k in ("bench", "crop", "aim", "board", "mixed", "batch", "ready", "jobs", "many", "busy", "restore", "solo"):
        if k in fixture.split("."):
            return k if k in ("bench", "crop", "aim") else "board"
    return "den"


def case(name, fixture, *sequence, start="", why="", rows=DEFAULT, entry=None):
    """One ID per path. Only an audit records each visual checkpoint."""
    screen = name.partition(".")[0]
    module = dict(root="mod", files="mod", startup="mod", windows="chrome",
                  input="input", knobs="bench", compare="bench").get(screen, screen)
    result = []
    for n, instruction in enumerate(("start place=" + initial(fixture) + " " + start, *sequence)):
        action, _, assertions = instruction.partition(" ")
        result.append(dict(input=action, checks=checks(assertions),
                           checkpoint=None if "closed=true" in assertions else
                           "before" if not n else f"{n:02d}-{action.split(':')[0]}"))
    terms = result[-1]["checks"]
    if not why:
        why = "After " + result[-1]["input"] + " expect " + ", ".join(
            f"{k} {op} " + (str(v) if v is not None else "previous" if op in "<>=" and op != "=" else "null" if op == "=" else "")
            for k, op, v in terms).rstrip()
    entry = entry or ("Shell" if "standalone" in fixture else "Root") + "/" + initial(fixture)
    CASES.append(dict(id=name, screen=screen, source=f"src/gui/{module}.rs", entry=entry,
                      precondition=f"{fixture} fixture, fresh isolated session. " +
                      " ".join(("start", "place=" + initial(fixture), start)).rstrip(),
                      fixture=fixture, steps=result, displays=list(rows), expected=why))


def shortcuts(screen, fixture, table):
    """Binding names and effect predicates are maintained separately from product cmd()."""
    for command, binding, check, *prep in table:
        mode = fixture
        if prep and prep[0].startswith("/"):
            mode = prep.pop(0)[1:]
        for ordinal, key in enumerate(binding.split(), 1):
            slug = command.replace("+", ".plus")
            if slug.endswith("-"):
                slug = slug[:-1] + ".minus"
            name = f"{screen}.key.{slug}" + (f".alt{ordinal - 1}" if ordinal > 1 else "")
            BINDINGS[(screen, command, key)] = name
            case(name, mode, *prep, f"key:{key} {check}",
                 rows=MOTION if command == "ride" else DEFAULT)
