"""Read the GPUI verifier's output and check provenance, decisions and exact repetitions."""
import collections
import hashlib
import json
import re

from inventory import read
from spec import OUT


def require(test, message):
    if not test:
        raise ValueError(message)


def name(value):
    require(re.fullmatch(r"[a-zA-Z0-9_-]+", value), f"Invalid evidence name {value!r}")
    return value


def file_hash(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def journal():
    path = OUT / "decisions/events.jsonl"
    observed, baselines = {}, {}
    if path.exists():
        for line in path.read_text(encoding="utf-8").splitlines():
            d = json.loads(line)
            if d["action"] == "approve":
                baselines[d["key"]] = d
            else:
                observed[d["run"], d["key"]] = d
    return observed, baselines, file_hash(path) if path.exists() else hashlib.sha256(b"").hexdigest()


def fraction(num, den):
    require(0 <= num <= den, f"invalid fraction {num}/{den}")
    return dict(numerator=num, denominator=den, percent=round(num * 100 / den, 3) if den else None)


def check_status(spec, row):
    """Require one recorded assertion result per expected predicate and no invented passes."""
    key = f'{row["display"]}/{row["id"]}'
    recorded, expected = row["steps"], spec["steps"]
    require(len(recorded) <= len(expected), "extra step at " + key)
    failed = False
    for i, s in enumerate(recorded):
        want = expected[i]
        require(s["index"] == i and s["input"] == want["input"] and s["checkpoint"] == want["checkpoint"],
                f"step changed at {key}/{i}")
        require(bool(s["frame"]) == bool(s["checkpoint"]), f"frame count at {key}/{i}")
        if s["frame"]:
            require(s["state"]["ready"] is True and s["bounds"], f"unready frame at {key}/{i}")
        if s["input"].partition(":")[0] not in ("start", "wait"):
            require(s["dispatched"], f"empty trace at {key}/{i}")
        require([[c["field"], c["op"], c["expected"]] for c in s["checks"]] == want["checks"],
                f"predicate list changed at {key}/{i}")
        for q in s["checks"]:
            require(type(q["pass"]) is bool and not (q["pass"] and q["missing"]), f"invalid predicate at {key}/{i}")
            failed |= not q["pass"]
    complete = len(recorded) == len(expected)
    status = ("fail" if failed else "pass") if complete else "blocked"
    require(row["status"] == status and bool(row["error"]) == (not complete), f"incorrect status at {key}")
    require(row["stopped_at"] == (None if complete else expected[len(recorded)]), f"wrong stop at {key}")


def check_point(checkpoint, key, frame, run, log):
    require(checkpoint["current"] is True and checkpoint["key"] == key and checkpoint["frame"] == frame,
            f"stale or different GPUI capture at {key}")
    if not log:
        return
    decisions, baselines, _ = log
    d = decisions.get((run, key))
    b = baselines.get(key)
    require(checkpoint["decision"] == d and checkpoint["reference"] == b, f"stale decision export at {key}")

    def current(event):
        return event["token"] == checkpoint["token"] and event["frame"] == frame

    review = "pending" if not d else d["action"] if current(d) else "stale"
    baseline = "none" if not b else "approved" if current(b) else "stale"
    require((checkpoint["review"], checkpoint["baseline"]) == (review, baseline), f"status conflation at {key}")
    if review == "issue":
        require(d["note"].strip(), f"missing issue text at {key}")


class Evidence:
    def __init__(self, registry, log=None):
        self.registry = registry
        self.cases = {c["id"]: c for c in registry["cases"]}
        self.displays = {d["id"]: d for d in registry["matrix"]}
        self.log = log
        self.rows, self.points, self.runs, self.refs, self.files, self.sheets = {}, {}, {}, {}, {}, {}

    def add(self, run, trusted=None):
        root = OUT / "runs" / name(run)
        require(root.resolve().parent == (OUT / "runs").resolve(), "unexpected run location")
        meta = read(root / "run.json")
        require(run not in self.runs, "duplicate set " + run)
        require(read(root / "registry.json") == self.registry, "snapshot differs from inventory for " + run)
        require(meta["registry_sha256"] == file_hash(root / "registry.json")
                and meta["revision"] == self.registry["revision"]
                and meta["source_sha256"] == meta["revision"].partition("+source.")[2]
                and meta["seed"] == self.registry["seed"], "bad provenance for " + run)
        verified = read(root / "verified.json")
        require(verified["run"] == run and verified["registry"] == meta["registry"]
                and verified["results_sha256"] == file_hash(root / "results.jsonl"),
                f"run --lab {run} --verify again before reporting")
        if self.log:
            require(verified["journal_sha256"] == self.log[2], f"decisions changed, rerun --lab {run} --verify")
        self.runs[run] = {**meta, "results_sha256": verified["results_sha256"],
                          "verification": f"runs/{run}/verified.json", "verified_images": verified["images"]}
        checks = {p["key"]: p for p in verified["checkpoints"]}
        require(len(checks) == len(verified["checkpoints"]) == verified["captured"], "duplicate verified key")
        paths = set()
        with (root / "results.jsonl").open(encoding="utf-8") as file:
            count = 0
            for line, text in enumerate(file, 1):
                row = json.loads(text)
                display, case = row["display"], row["id"]
                pair = display, case
                d, c = self.displays[display], self.cases[case]
                require(pair not in self.rows and display in c["displays"] and meta["platform"] == d["os"]
                        and c["screen"] == row["screen"], f"duplicate or inapplicable {pair}")
                check_status(c, row)
                count += 1
                self.rows[pair] = row
                self.refs[pair] = dict(run=run, path=f"runs/{run}/results.jsonl", line=line)
                for i, s in enumerate(row["steps"]):
                    if not s["frame"]:
                        continue
                    key = f"{display}/{case}/{i}"
                    cp = checks.pop(key)
                    check_point(cp, key, s["frame"], run, self.log)
                    paths.add(cp["frame"])
                    self.points[key] = cp
                    v = s["state"]
                    if i == 0:
                        require([v["width"], v["height"], v["scale"], v["lang"], v["motion"]] ==
                                [d["width"], d["height"], d["scale"], d["lang"], d["motion"]],
                                f"measured profile differs from plan at {key}")
        require(count == meta["planned"] and not checks, f"incomplete result stream in {run}")
        require(paths == set(verified["png_sha256"]) and len(paths) == verified["images"], f"frame manifest at {run}")
        for path, digest in verified["png_sha256"].items():
            require(re.fullmatch(r"frames/[a-f0-9]{64}-\d+x\d+\.png", path), f"unexpected frame path {path}")
            if trusted and path in trusted.files:
                require(trusted.files[path] == digest, "inconsistent shared image " + path)
            else:
                require(file_hash(OUT / path) == digest, "PNG changed since GPUI verification " + path)
            self.files[path] = digest
        index = root / "sheets/index.json"
        if self.log and index.is_file():
            keys = set()
            for page in read(index):
                require(page["image"] == f'{page["page"]:03}.png' and (index.parent / page["image"]).is_file(),
                        "missing GPUI review page")
                for pos, tile in enumerate(page["tiles"], 1):
                    for key, token in zip(tile["keys"], tile["tokens"], strict=True):
                        p = self.points[key]
                        require(key not in keys and p["frame"] == tile["image"] and p["token"] == token,
                                "sheet grouping mismatch at " + key)
                        keys.add(key)
                        self.sheets[key] = dict(path=f'runs/{run}/sheets/{page["image"]}', tile=pos,
                                                signature=page["signature"])
            require(keys == {p["key"] for p in verified["checkpoints"]}, "missing sheet coverage")


def compare(first, repeat):
    """Match by case/profile, preserving even native failures. No pixel tolerance."""
    drift, scopes = [], collections.defaultdict(collections.Counter)
    for pair, row in first.rows.items():
        key = "/".join(pair)
        display = first.displays[pair[0]]
        counts = collections.Counter()
        counts["cases"] = 1
        counts["steps"] = len(row["steps"])
        counts["frames"] = sum(bool(s["frame"]) for s in row["steps"])
        replay = repeat.rows.get(pair)
        fields = []
        if replay is None:
            fields.append("missing replay")
        else:
            counts["compared"] = 1
            left = first.runs[first.refs[pair]["run"]]
            right = repeat.runs[repeat.refs[pair]["run"]]
            require(first.refs[pair]["run"] != repeat.refs[pair]["run"] and left["binary"] == right["binary"],
                    f"need a second invocation of the same binary at {key}")
            fields = [k for k in row if k != "steps" and row[k] != replay[k]]
            if len(row["steps"]) != len(replay["steps"]):
                fields.append("length")
            counts["outcomes"] = int(not fields)
            for i, (s, q) in enumerate(zip(row["steps"], replay["steps"])):
                diff = [k for k in s if k != "elapsed_ms" and s[k] != q[k]]
                fields.extend(f"{i}/{k}" for k in diff)
                counts["pixels"] += bool(s["frame"] and "frame" not in diff)
                counts["observations"] += not (set(diff) - {"frame"})
                counts["identical"] += not diff
        if fields:
            drift.append(dict(pair=key, differences=fields))
        else:
            counts["exact"] = 1
        for scope in ("all", display["os"], f'{display["os"]}/{display["renderer"]}'):
            scopes[scope].update(counts)

    def totals(c):
        return dict(pairs=fraction(c["exact"], c["cases"]),
                    steps=fraction(c["identical"], c["steps"]),
                    outcomes=fraction(c["outcomes"], c["cases"]),
                    observations=fraction(c["observations"], c["steps"]),
                    pixels=fraction(c["pixels"], c["frames"]), compared=c["compared"])

    return dict(**totals(scopes.pop("all")), scopes={k: totals(c) for k, c in scopes.items()},
                changes=drift, repeats=repeat.runs)
