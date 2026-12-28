"""Build and independently reconcile the developer UI registry. Standard library only."""
import argparse
import collections
import copy
import hashlib
import json
import re
import subprocess
from pathlib import Path

from spec import ROOT, WORK, SOURCE, SEED, BINDINGS, MATRIX, scenarios

CASES = scenarios()
import styling
import links
import rendered

GUARD = Path(__file__).with_name("guard.json")
CMD = re.compile(r'\bcmd\(\s*"([^"]+)"\s*,\s*&\[(.*?)\],')
EVENTS = re.compile(
    r"\.(on_(?!(?:bar|gauge|knob|next_frame|num|overview|pano|picture|strip|view)\b)\w+|"
    r"capture_\w+|tooltip|window_control_area|"
    r"block_mouse_except_scroll)\s*\(|\bsurface\s*\("
)
ELEMENTS = re.compile(
    r"\.(?:measured|id|track_scroll|track_focus|focus_visible|tab_index|tab_stop|"
    r"button|sign|main|quiet|fold|choice|check|tool|press|reach|overflow_[xy]_scroll|"
    r"role|aria_label|cursor_pointer|cursor_grab|cursor_crosshair)\s*\("
)
POINTER = {"click", "ctrl", "right", "double", "shift", "press", "drag", "shiftdrag", "release", "midpress", "middrag", "midrelease", "hover", "wheel"}
ACTIONS = POINTER | {"start", "key", "hold", "text", "compose", "unmark", "drop", "resize", "wait", "worker", "native", "reader", "request-close", "reopen"}


def write(path, data, indent=2):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=indent, sort_keys=True) + "\n", encoding="utf-8", newline="\n")


def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def sha(data):
    return hashlib.sha256(data).hexdigest()


def revision():
    git = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    material = [ROOT / "Cargo.toml", ROOT / "Cargo.lock", ROOT / "build.rs", GUARD,
                ROOT / "ui_lab/identity.rs", *(ROOT / "src").rglob("*.rs"),
                *(ROOT / "languages").glob("*.json"), *(ROOT / "assets/font").glob("*.ttf"),
                *(p for p in (ROOT / "ui_lab").glob("*.py") if not p.name.startswith("report"))]
    h = hashlib.sha256()
    for name in sorted(p.relative_to(ROOT).as_posix() for p in material):
        h.update(name.encode() + b"\0")
        content = (ROOT / name).read_bytes()
        h.update(content if name.endswith(".ttf") else content.replace(b"\r\n", b"\n"))
    return f"{git}+source.{h.hexdigest()}"


def sources():
    return {p.relative_to(SOURCE).with_suffix("").as_posix(): p.read_text(encoding="utf-8")
            for p in sorted(SOURCE.rglob("*.rs")) if "lab" not in p.relative_to(SOURCE).parts}


def scan(code):
    """Use source-order registration ordinals, not line numbers, as stable keys."""
    actual, sites, controls, counts = {}, {}, {}, collections.Counter()
    for module, data in code.items():
        name = "root" if module == "mod" else module
        for match in CMD.finditer(data):
            cmd, raw = match.groups()
            counts[name] += 1
            for key in re.findall('"([^"]+)"', raw):
                identity = (name, cmd, key)
                if identity in actual:
                    raise ValueError(f"duplicate binding {identity}")
                actual[identity] = data.count("\n", 0, match.start()) + 1
        method = None
        for n, line in enumerate(data.splitlines(), 1):
            if line.lstrip().startswith("//"):
                continue
            fn = re.search(r"\bfn (\w+)", line)
            if fn:
                method = fn[1]
            clean = " ".join(line.strip().split())
            for event in EVENTS.findall(line.replace("r.on_drop(p, window, cx)", "")):
                tag = f"{module}.{method}.{event or 'surface'}"
                sites.setdefault(tag, []).append((n, clean))
            if ELEMENTS.search(line):
                controls.setdefault(f"{module}.{method}", []).append(clean)
    return actual, sites, controls, dict(counts)


# In source order per module. The target can be a visible child of the host.
HOSTS = {
    "aim": [("rack", "aim.scroll.rack", "rack")],
    "bench": [("points", "bench.tracker", "10"), ("rack", "knobs.rack", "rack")],
    "board": [("card", "board.long", "card"), ("jobs", "board.many", "1")],
    "crop": [("shots", "crop.scroll.shots", "1")],
    "den": [("picks", "den.tray.large", "tray-box"), ("videos", "den.large", "2"), ("about", "den.scroll.about", "about"),
            ("options", "den.scroll.options", "options")],
    "mod": [("help", "root.help.bench", "help"), ("lots", "files.scroll", "lots"),
            ("files-card", "files.scroll.card", "files-card")],
    "model": [("models", "den.scroll.models", "model-list")],
}
SCROLL = re.compile(r"(?:\.overflow_(?:[xy]_)?scroll|\buniform_list)\s*\(")


def scroll_hosts(code, cases):
    sites, ids = [], {c["id"]: c for c in cases}
    for module in sorted(code.keys() | HOSTS.keys()):
        lines = [i for i, line in enumerate(code.get(module, "").splitlines(), 1)
                 if not line.lstrip().startswith("//") for _ in SCROLL.finditer(line)]
        hosts = HOSTS.get(module, [])
        if len(lines) != len(hosts):
            raise ValueError(f"Scroll host count changed in {module}")
        for line, (host, case, target) in zip(lines, hosts):
            steps = [i for i, s in enumerate(ids.get(case, {}).get("steps", []))
                     if s["input"].split(":")[:2] == ["wheel", target]]
            if not steps:
                raise ValueError(f"Missing wheel for {module}/{host} in {case}")
            sites.append(dict(host=f"{module}/{host}", source=f"src/gui/{module}.rs:{line}",
                              case=case, target=target, steps=steps))
    return sites


def validate(cases, code, lock=None):
    problems = []
    actual, sites, controls, counts = scan(code)
    ids = {c["id"]: c for c in cases}
    if not ids or len(ids) != len(cases):
        problems.append("empty registry or duplicate case ID")
    declarations = sum(len(re.findall(r"(?m)^\s*cmd\(", s)) for s in code.values())
    if declarations != sum(counts.values()):
        problems.append("unparsed command declaration")
    if set(BINDINGS) != set(actual):
        problems.append(f"binding drift {sorted(set(actual) ^ set(BINDINGS))}")
    for key, name in BINDINGS.items():
        if name not in ids or ids[name]["steps"][-1]["input"] != "key:" + key[-1]:
            problems.append(f"missing shortcut {name} {key}")
    known = links.mapping()
    crosswalk = []
    for tag in sorted(set(known) | set(sites)):
        actual_sites, assigned = sites.get(tag, []), known.get(tag, [])
        if len(assigned) != len(actual_sites):
            problems.append(f"unregistered handler {tag} has {len(actual_sites)} sites for {len(assigned)} links")
        for i, ((line, excerpt), ref) in enumerate(zip(actual_sites, assigned), 1):
            if ref not in ids:
                problems.append(f"missing scenario {ref} for {tag}")
            crosswalk.append(dict(site=f"{tag}.{i}", case=ref, excerpt=excerpt,
                                  location=f"src/gui/{tag.split('.')[0]}.rs:{line}"))
    scope = {row["id"] for row in MATRIX}
    pointers = collections.defaultdict(list)
    for c in cases:
        k = c["id"]
        if not re.fullmatch(r"[a-z0-9.-]+", k) or not all(c[t] for t in (
            "source", "expected", "entry", "fixture", "precondition", "steps", "displays"
        )):
            problems.append("incomplete case " + k)
        rows = c["displays"]
        if set(rows) - scope or len(set(rows)) != len(rows):
            problems.append("display selection " + k)
        if c["steps"][0]["input"] != "start" or len(c["steps"]) < 2:
            problems.append("missing initial state or interaction " + k)
        if not c["steps"][-1]["checks"]:
            problems.append("missing result assertion " + k)
        for i, s in enumerate(c["steps"]):
            op, _, arg = s["input"].partition(":")
            sampled_tick = k.endswith(".sampled") and op == "wait" and s["checks"]
            if op not in ACTIONS or not (s["checkpoint"] or sampled_tick or ["closed", "=", True] in s["checks"]):
                problems.append(f"invalid action or checkpoint at {k}/{i}")
            if op in POINTER:
                pointers[(c["screen"], arg.partition(":")[0])].append([k, i, op])
    for screen, targets in links.POINTER.items():
        for selector in targets.split():
            users = pointers[screen, selector]
            if not users or (screen != "windows" and not any(op != "hover" for _, _, op in users)):
                problems.append(f"no direct interaction for {screen}/{selector}")
    names = set(re.findall(r'(?:(?:num|filler)!\(|name:\s*)"(\w+)"', code["knobs"]))
    expected = set(styling.NUMBERS) | set(styling.PICKS)
    if names != expected:
        problems.append(f"unregistered style parameter {sorted(names ^ expected)}")
    if set(p.stem for p in (ROOT / "languages").glob("*.json")) - {d["lang"] for d in MATRIX}:
        problems.append("a shipped language has no display profile")
    # Pin the complete declarations for optional audits without maintaining
    # a second copy of the test list, keyboard bindings and display profiles.
    def signature(records):
        return dict(count=len(records), sha256=sha(json.dumps(records, sort_keys=True).encode()))

    stamp = dict(
        scenarios=signature({k: [c["fixture"], c["steps"], c["displays"]] for k, c in ids.items()}),
        methods={k: sha("\n".join(v).encode())[:16] for k, v in controls.items()},
        handlers={k: sha("\n".join(s for _, s in v).encode())[:16] for k, v in sites.items()},
        bindings=signature({"|".join(k): v for k, v in BINDINGS.items()}),
        matrix=signature(MATRIX),
    )
    if lock is not None:
        for section in stamp:
            a, b = stamp[section], lock[section]
            changed = [key for key in set(a) | set(b) if a.get(key) != b.get(key)]
            if changed:
                problems.append(f"{section} inventory drift {sorted(changed)}")
    audit_scroll = scroll_hosts(code, cases)
    if problems:
        raise ValueError("\n".join(problems))
    audit = dict(scroll_hosts=audit_scroll, commands=counts, bindings=[dict(screen=m, command=c, key=k, case=BINDINGS[m, c, k], line=n)
                 for (m, c, k), n in sorted(actual.items())],
                 tests=sum(s.count("#[test]") for s in code.values()),
                 clicks=sum(len(v) for k, v in sites.items() if k.endswith(".on_click")),
                 control_lines=sum(map(len, controls.values())), registrations=crosswalk,
                 pointers={f"{k}/{s}": paths for (k, s), paths in pointers.items()})
    return stamp, audit


def generate():
    data = sources()
    _, audit = validate(CASES, data, read(GUARD))
    # Exact locations come from the audit itself. A scenario that spans
    # several handlers can point to its screen module without a line number.
    locations = {r["case"]: r["location"] for r in audit["registrations"]}
    locations.update({h["case"]: h["source"] for h in audit["scroll_hosts"]})
    for b in audit["bindings"]:
        module = "mod" if b["screen"] == "root" else b["screen"]
        locations[b["case"]] = f'src/gui/{module}.rs:{b["line"]}'
    cases = [dict(c, source=locations.get(c["id"], c["source"])) for c in CASES]
    return dict(schema=1, revision=revision(), seed=SEED, matrix=MATRIX, cases=cases, audit=audit)


def negative_tests():
    lock = read(GUARD)
    code = sources()
    changed = dict(code)
    changed["den"] += '\nfn added() { div().measured("unregistered").on_click(|_,_,_| {}); }\n'
    removed = [c for c in CASES if c["id"] != "board.stop.working"]
    missing = copy.deepcopy(CASES)
    next(c for c in missing if c["id"] == "aim.layout")["steps"].pop(1)
    new_id = dict(code, den=code["den"].replace('measured("every")', 'measured("extra")'))
    no_wheel = [c for c in CASES if c["id"] != "den.scroll.options"]
    new_scroll = dict(code, den=code["den"] + "\ndiv().overflow_y_scroll()")
    for why, needle, tests, src in [
        ("omit-wheel", "Missing wheel", no_wheel, code),
        ("add-scroll", "Scroll host count changed", CASES, new_scroll),
        ("omit-stop", "missing scenario board.stop.working", removed, code),
        ("add-button", "unregistered handler den.added.on_click", CASES, changed),
        ("omit-choice", "no direct interaction for aim/layout-1", missing, code),
        ("rename-selector", "methods inventory drift", CASES, new_id),
    ]:
        try:
            validate(tests, src, lock)
        except ValueError as e:
            if needle not in str(e):
                raise
            print(f"Detected {why}  {str(e).splitlines()[0]}")
        else:
            raise RuntimeError(f"Guard accepted {why}")
    fake = dict(display="desk", id="test-only", steps=[dict(
        state={"place": "den", "lang": "en-US"}, frame="test", bounds={"added-button": [0] * 8})])
    try:
        rendered.audit([fake], require_all=False)
    except ValueError as exc:
        if "unregistered painted selector" not in str(exc):
            raise
        print(f"Detected new-painted-control  {exc}")
    else:
        raise RuntimeError("Accepted an unregistered GPUI control")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--accept-inventory", action="store_true", help="Replace the source and case census after inspecting the changes")
    parser.add_argument("--self-test", action="store_true", help="Require all in-memory omissions or additions to be rejected")
    args = parser.parse_args()
    if args.accept_inventory:
        stamp, _ = validate(CASES, sources())
        write(GUARD, stamp)
    registry = generate()
    if args.self_test:
        negative_tests()
    if WORK.resolve() != WORK:
        raise ValueError("Redirected lab workspace")
    write(WORK / "registry.json", registry)
    a = registry["audit"]
    print(f"{sum(a['commands'].values())} commands, {len(a['bindings'])} bindings, {a['clicks']} clicks, {a['tests']} tests")
    print(f"{len(a['registrations'])} event sites, {len(CASES)} scenarios, {sum(len(c['displays']) for c in CASES)} required runs")


if __name__ == "__main__":
    main()
