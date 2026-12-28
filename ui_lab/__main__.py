"""Explore GoblinScript in GPUI with isolated synthetic fixtures."""
import argparse
import json
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from spec import ROOT, MATRIX, SEED, WORK, scenarios

OS = "windows" if sys.platform == "win32" else sys.platform
DISPLAYS = {d["id"]: d for d in MATRIX if d["os"] == OS}
# Fixture and real inputs to open the view. Other states need only --do.
SCREENS = {
    "den": ("small", ""), "board": ("mixed", ""), "bench": ("bench", ""),
    "crop": ("crop", ""), "aim": ("aim", ""), "settings": ("small", "click:menu"),
    "help": ("small", "key:f1"), "link": ("small", "click:link"),
    "files": ("solo.storage", "click:menu click:files"), "leave": ("busy", "key:ctrl-q"),
    "knobs": ("bench.fine", ""), "compare": ("bench.versus", "click:versus"),
    "cli.crop": ("standalone.crop.cli", ""), "cli.aim": ("standalone.aim.cli", ""),
    "cli.bench": ("standalone.bench.cli", ""), "api.bench": ("standalone.bench.api", ""), "loading": ("bench.loading", ""), "tray": ("folders.shelves", "click:tray"),
    "splash": ("splash", ""),
}


def select(names, display=None):
    """Run each selected test once on its first applicable local profile."""
    rows = {}
    for name in names:
        found = False
        for case in scenarios():
            if name not in (case["screen"], case["id"]):
                continue
            profile = next((d for d in case["displays"] if d in DISPLAYS and (not display or display == d)), None)
            if profile:
                found = True
                rows[case["id"]] = (DISPLAYS[profile], case)
        if not found:
            raise ValueError(f"No {display or OS} checks for {name!r}. Try 'lab list'.")
    return list(rows.values())


def scene(args):
    default = "motion" if args.screen == "splash" else "desk"
    if OS == "linux":
        default = "linux-motion" if default == "motion" else "linux"
    display = DISPLAYS[args.display or default].copy()
    if args.size:
        if not re.fullmatch(r"[0-9]+x[0-9]+", args.size):
            raise ValueError("--size expects WIDTHxHEIGHT, e.g. 960x640")
        display["width"], display["height"] = map(int, args.size.split("x"))
        if display["width"] < 960 or display["height"] < 640:
            raise ValueError("The application minimum is 960x640.")
    if args.lang:
        display["lang"] = args.lang
    fixture, setup = SCREENS[args.screen]
    actions = ["start", *setup.split(), *shlex.split(args.do)]
    return dict(screen=args.screen, seed=SEED, display=display, fixture=fixture, actions=actions)


def execute(mode, plan, work):
    # Cargo chooses the right feature build even after a normal application build.
    command = ["cargo", "run", "--quiet", "--locked", "--features", "ui-lab", "--",
               "--lab", work.name, "--quick", mode]
    return subprocess.run(command, cwd=ROOT, input=json.dumps(plan).encode()).returncode


def publish(image, dest):
    image.replace(dest)
    print(dest)


def run(args, work):
    if args.command == "check":
        rows = select(args.tests, args.display)
        code = execute("check", [SEED, rows], work)
        for image in work.glob("*.png"):
            publish(image, WORK / image.name)
        return code

    if args.command != "inspect":
        if not re.fullmatch(r"[a-zA-Z0-9_-]+", args.name):
            raise ValueError("Use letters, numbers, - or _ in a snapshot name.")
        folder = WORK / f"snapshot-{args.name}"
        if folder.resolve() != folder:
            raise ValueError("Redirected snapshot folder.")
        if args.command == "snapshot" and folder.exists():
            raise ValueError(f"Snapshot {args.name!r} exists. Choose a new name.")
    if args.command == "compare":
        if not (folder / "scene.json").is_file() or not (folder / "before.png").is_file():
            raise ValueError(f"No complete snapshot {args.name!r}. Run 'lab snapshot' first.")
        plan = json.loads((folder / "scene.json").read_text(encoding="utf-8"))
        if plan["screen"] != args.screen:
            raise ValueError(f"Snapshot {args.name!r} belongs to {plan['screen']}.")
        shutil.copyfile(folder / "before.png", work / "before.png")
    else:
        plan = scene(args)
    steps = [dict(input=action, checks=[], checkpoint=None) for action in plan["actions"]]
    case = dict(id=args.screen, screen=args.screen, fixture=plan["fixture"], steps=steps,
                source="", entry="", expected="", precondition="", displays=[plan["display"]["id"]])
    mode = "compare" if args.command == "compare" else "inspect"
    code = execute(mode, [plan["seed"], [(plan["display"], case)]], work)
    if code:
        return code
    if args.command == "inspect":
        publish(work / "actual.png", WORK / f"{args.screen}.png")
    elif args.command == "snapshot":
        folder.mkdir()
        (folder / "scene.json").write_text(json.dumps(plan, indent=2), encoding="utf-8")
        publish(work / "actual.png", folder / "before.png")
    else:
        print(folder / "before.png")
        publish(work / "actual.png", folder / "after.png")
        if (work / "diff.png").exists():
            publish(work / "diff.png", folder / "diff.png")
        else:
            (folder / "diff.png").unlink(missing_ok=True)
    return code


def main():
    parser = argparse.ArgumentParser(prog="lab", description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    listing = commands.add_parser("list", help="show screens, profiles and regression groups or case IDs")
    listing.add_argument("group", nargs="?")
    for name, help_text in [("inspect", "render the final state and print its selectors"),
                            ("snapshot", "save a named PNG and the actions to reproduce it"),
                            ("compare", "replay a snapshot and count changed pixels")]:
        cmd = commands.add_parser(name, help=help_text)
        cmd.add_argument("screen", choices=SCREENS, metavar="SCREEN")
        if name == "compare":
            cmd.add_argument("--against", dest="name", required=True, metavar="NAME")
            continue
        if name == "snapshot":
            cmd.add_argument("--name", required=True)
        cmd.add_argument("--display", choices=DISPLAYS)
        cmd.add_argument("--size", metavar="WIDTHxHEIGHT")
        cmd.add_argument("--lang", choices=["en-US", "zh-CN"])
        cmd.add_argument("--do", default="", metavar="ACTIONS",
                         help='e.g. "click:play click:shot+ key:right wait:500" or "press:scrub:.2 drag:scrub:.4 release:scrub:.4"')
    check = commands.add_parser("check", help="run a group or exact case IDs, saving only failures")
    check.add_argument("tests", nargs="+", metavar="GROUP_OR_ID")
    check.add_argument("--display", choices=DISPLAYS, help="filter to a particular test profile")
    args = parser.parse_args()
    if args.command == "list":
        if args.group:
            print(" ".join(c["id"] for _, c in select([args.group])))
        else:
            print("Screens  ", *SCREENS)
            print("          den = Videos, board = Queue, bench = Edit")
            print("Profiles ", *DISPLAYS)
            print("Checks   ", *sorted({c["screen"] for c in scenarios()}))
            print("lab inspect SCREEN shows live selectors. lab list GROUP shows test IDs.")
        return 0
    if WORK.resolve() != WORK:
        raise ValueError("Redirected lab workspace.")
    WORK.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=WORK, prefix="run-") as work:
        return run(args, Path(work))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError) as error:
        sys.exit(f"lab: {error}")
