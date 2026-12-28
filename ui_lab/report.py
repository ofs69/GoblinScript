"""Produce a local report from GPUI evidence. No UI, image generation or input here."""
import argparse
import collections
import csv
import json
import math
import re

import inventory
import rendered
import report_paths
from spec import ROOT, OUT
from report_checks import Evidence, check_status, check_point, compare, fraction, journal, name, require

ISSUE = re.compile(r"\bUI-[0-9]{3,}\b")
COMPLETE = ("pass", "fail")
DECIDED = ("ok", "issue")


def rows(out, filename, header, data):
    with (out / filename).open("w", encoding="utf-8", newline="") as file:
        csv.writer(file, dialect="excel-tab", lineterminator="\n").writerows([header, *data])


def format_measure(m):
    if m["percent"] is None:
        return "0/0 (n/a)"
    return f'{m["numerator"]}/{m["denominator"]} ({m["percent"]:.3f}%)'


def summary(pairs):
    runs = collections.Counter(pair["execution"] for pair in pairs)
    assertions = collections.Counter()
    visual = collections.Counter()
    ids = collections.defaultdict(list)
    approved, times = 0, []
    for pair in pairs:
        ids[pair["id"]].append(pair["execution"] in COMPLETE)
        for step in pair["steps"]:
            assertions.update(q["result"] for q in step["checks"])
            if step["checkpoint"]:
                visual[step["review"]] += 1
                approved += step["baseline"] == "approved"
            if step["elapsed_ms"] is not None:
                times.append((step["elapsed_ms"], step["key"]))
    times.sort()
    measures = {
        "cases_any": fraction(sum(map(any, ids.values())), len(ids)),
        "cases_all": fraction(sum(map(all, ids.values())), len(ids)),
        "case_profiles": fraction(runs["pass"] + runs["fail"], runs.total()),
        "assertions": fraction(assertions["pass"] + assertions["fail"], assertions.total()),
        "captured": fraction(visual.total() - visual["missing"], visual.total()),
        "reviewed": fraction(visual["ok"] + visual["issue"], visual.total()),
        "approved": fraction(approved, visual.total())
    }
    timing = dict(samples=len(times))
    if times:
        timing.update(p50=times[math.ceil(.5 * len(times)) - 1][0], p99=times[math.ceil(.99 * len(times)) - 1][0],
                      worst=times[-1][0], slowest_key=times[-1][1])
    return dict(measures=measures, cases=runs, checks=assertions, visual=visual, elapsed_ms=timing)


def assemble(evidence, gaps):
    pairs = []
    for display, d in evidence.displays.items():
        for case, c in evidence.cases.items():
            if display not in c["displays"]:
                continue
            row = evidence.rows.get((display, case))
            reason = row["error"] if row else gaps.get(d["os"], "No run provided for this pair")
            status = row["status"] if row else "unavailable" if d["os"] in gaps else "missing"
            pair = dict(id=case, display=display, os=d["os"], screen=c["screen"], source=c["source"],
                        native=any(s["input"].startswith("native:") for s in c["steps"]),
                        fixture=c["fixture"], expected=c["expected"], entry=c["entry"], precondition=c["precondition"],
                        execution=status, reason=reason, evidence=evidence.refs.get((display, case)), steps=[])
            for i, step in enumerate(c["steps"]):
                key = f"{display}/{case}/{i}"
                obs = row["steps"][i] if row and i < len(row["steps"]) else None
                point = evidence.points.get(key)
                checks = []
                for j, (field, op, value) in enumerate(step["checks"]):
                    if obs:
                        check = obs["checks"][j]
                        result = "pass" if check["pass"] else "fail"
                    else:
                        check = {"field": field, "op": op, "expected": value}
                        result = "not-run"
                    checks.append(dict(check, result=result, key=f"{key}#{j}"))
                visual = step["checkpoint"] is not None
                before = next((v["frame"] for v in reversed(pair["steps"]) if v["frame"]), None)
                review = point["review"] if point else "missing" if visual else None
                current = point["frame"] if point else None
                strip = None
                if current and i and pair["steps"][-1]["frame"]:
                    path = f'runs/{pair["evidence"]["run"]}/comparisons/{display}--{case}--{i}.png'
                    if (OUT / path).is_file():
                        strip = path
                record = dict(key=key, input=step["input"], executed=bool(obs), checks=checks,
                              checkpoint=step["checkpoint"], frame=current, before=before, comparison=strip,
                              elapsed_ms=obs["elapsed_ms"] if obs else None,
                              dispatched=obs["dispatched"] if obs else None,
                              review=review, baseline=point["baseline"] if point else None,
                              token=point["token"] if point else None, sheet=evidence.sheets.get(key),
                              decision=point["decision"] if point else None)
                pair["steps"].append(record)
            pairs.append(pair)
    return pairs


def write_tables(folder, pairs, census):
    missing, failures, checkpoints, grid = [], [], [], []
    rows(folder, "cases.tsv", ["id", "screen", "source", "entry", "fixture", "precondition", "expected",
                              "profiles", "passed", "failed", "blocked", "unavailable", "missing"],
         report_paths.cases(pairs))
    for p in pairs:
        key = f'{p["display"]}/{p["id"]}'
        summary_row = summary([p])
        m = summary_row["measures"]
        grid.append([key, p["screen"], p["source"], p["execution"], p["reason"],
                     *(format_measure(m[v]) for v in ("assertions", "captured", "reviewed", "approved"))])
        if p["execution"] not in COMPLETE:
            missing.append(["case-profile", key, p["reason"]])
        for s in p["steps"]:
            note = (s["decision"] or {}).get("note", "")
            for q in s["checks"]:
                if q["result"] == "not-run":
                    missing.append(["assertion", q["key"], p["reason"]])
                if q["result"] == "fail":
                    failures.append([q["key"], s["input"], q["field"], q["op"], json.dumps(q["expected"]),
                                     json.dumps(q["observed"]), q["missing"], json.dumps(q["previous"]),
                                     s["before"], s["frame"], s["comparison"], note])
            if not s["checkpoint"]:
                continue
            if s["review"] == "missing":
                missing.append(["capture", s["key"], p["reason"]])
            if s["review"] not in DECIDED:
                why = p["reason"] if s["review"] == "missing" else s["review"]
                missing.append(["review", s["key"], why])
            sheet = s["sheet"] or {}
            checkpoints.append([s["key"], s["checkpoint"], s["input"], s["review"], note, s["baseline"],
                                s["before"], s["frame"], s["comparison"], sheet.get("path"), sheet.get("tile"),
                                s["token"], p["reason"] if s["frame"] is None else ""])
    rows(folder, "pairs.tsv", ["pair", "screen", "source", "execution", "reason",
                              "assertions", "captured", "reviewed", "approved"], grid)
    rows(folder, "outstanding.tsv", ["measure", "id", "reason"], missing)
    rows(folder, "failures.tsv", ["key", "input", "field", "op", "expected", "observed", "missing",
                                  "previous", "before", "actual", "comparison", "note"], failures)
    rows(folder, "checkpoints.tsv", ["key", "checkpoint", "input", "review", "note", "baseline", "before", "actual",
                                    "comparison", "GPUI page", "tile", "token", "reason"], checkpoints)
    rows(folder, "handlers.tsv", ["site", "source", "case", "excerpt"],
         [[r["site"], r["location"], r["case"], r["excerpt"]] for r in census["registrations"]])
    rows(folder, "bindings.tsv", ["screen", "command", "binding", "line", "case"],
         [[b["screen"], b["command"], b["key"], b["line"], b["case"]] for b in census["bindings"]])
    rows(folder, "scroll.tsv", ["host", "source", "target", "step", "dispatched", "frame"],
         [[h["host"], h["source"], h["target"], s["key"],
           any(e.startswith("Scroll(") for e in s["dispatched"] or []), s["frame"]]
          for h in census["scroll_hosts"] for p in pairs if p["id"] == h["case"]
          for i in h["steps"] for s in [p["steps"][i]]])


def execution_detail(rows):
    observed, groups = {}, {}
    for pair, row in rows.items():
        group = row["display"]
        if not row["steps"]:
            continue
        step = row["steps"][0]
        state = step["state"]
        meta = {k: state.get(k) for k in ("width", "height", "scale", "lang", "appearance", "motion", "zoom", "gpu")}
        groups[group] = groups.get(group, 0) + 1
        # The same display may be reused with a per-case settings fixture.
        if meta not in observed.setdefault(group, []):
            observed[group].append(meta)
    return {k: dict(starts=groups[k], observed=v) for k, v in observed.items()}


def reference_tables(folder, pairs, census, evidence, replay):
    """Flat indexes complement the raw observed state and the nested report."""
    repeat_rows, controls = [], []
    for pair, a in evidence.rows.items():
        b = replay.rows.get(pair)
        if b is None:
            continue
        left = evidence.refs[pair]["run"]
        right = replay.refs[pair]["run"]
        for i in range(max(len(a["steps"]), len(b["steps"]))):
            step = a["steps"][i] if i < len(a["steps"]) else {}
            compared = b["steps"][i] if i < len(b["steps"]) else {}
            differences = [k for k in sorted(step.keys() | compared.keys()) if
                           k != "elapsed_ms" and (k not in step or k not in compared or step[k] != compared[k])]
            path = f'runs/{left}/against-{right}/{pair[0]}--{pair[1]}--{i}.png'
            repeat_rows.append(["/".join(pair) + f"/{i}", left, right, a["status"], b["status"],
                                ",".join(differences) or "identical", step.get("frame"), compared.get("frame"),
                                path if (OUT / path).is_file() else ""])
    by_id = collections.defaultdict(list)
    for p in pairs:
        by_id[p["id"]].append(p)
    for key, scenarios in census["pointers"].items():
        for case, step, action in scenarios:
            for p in by_id[case]:
                s = p["steps"][step]
                controls.append([key, action, s["key"], s["executed"], p["execution"], s["frame"], p["reason"]])
    rows(folder, "repeat.tsv", ["key", "run", "repeat", "outcome", "repeat outcome", "step comparison",
                                "frame", "repeat frame", "comparison"], repeat_rows)
    rows(folder, "controls.tsv", ["target", "action", "key", "dispatched", "case status", "frame", "case blocker"], controls)


def findings(pairs, final):
    # Every failed assertion needs a finding, including failures with normal-looking pixels.
    # An explicitly reviewed visual problem also needs a finding, even on a passing scenario.
    docs = ROOT.parent / "docs/UI_FINDINGS.md"
    parts = re.split(r"^### (UI-\d{3,})\b", docs.read_text(encoding="utf-8") if docs.exists() else "", flags=re.M)
    blocks = dict(zip(parts[1::2], parts[2::2], strict=True))
    require(len(blocks) == len(parts[1::2]), "duplicate finding ID")
    required = ("Severity", "Scenarios", "Reproduce", "Expected", "Observed", "Evidence", "Source", "Recommendation")
    documented = {k for k, body in blocks.items() if all("**" + section + "**" in body for section in required)}
    # In these cases the same scenario also illustrates independent visual
    # issues. Associate the failed predicate with its specific finding.
    attribution = {
        "desk/root.order.den": "UI-007", "linux/root.order.den": "UI-049",
        "desk/input.outside": "UI-003", "linux/input.outside": "UI-003",
        "desk/crop.resize.row": "UI-070",
    }
    faults, issues, unmapped, cited = {}, {}, [], set()
    for pair in pairs:
        for step in pair["steps"]:
            if any(q["result"] == "fail" for q in step["checks"]):
                refs = [key for key, body in blocks.items() if f'`{pair["id"]}`' in body]
                identity = f'{pair["display"]}/{pair["id"]}'
                if key := attribution.get(identity):
                    body = blocks.get(key, "")
                    refs = [key] if f'`{identity}`' in body or f'`{pair["id"]}`' in body else []
                faults[step["key"]] = refs
                cited.update(refs)
                if not refs:
                    unmapped.append(step["key"])
            if step["review"] == "issue":
                refs = sorted(set(ISSUE.findall(step["decision"]["note"])))
                issues[step["key"]] = refs
                cited.update(refs)
                if not refs:
                    unmapped.append(step["key"])
    known = cited | set(blocks)
    result = dict(documented=fraction(len(documented & known), len(known) + len(unmapped)),
                  ids=sorted(known), missing=sorted(known - documented), unmapped=unmapped,
                  assertion_failures=faults, visual_issues=issues)
    if final:
        require(not result["missing"] and not unmapped, f"incomplete or unmapped findings {result['missing']}, {unmapped[:10]}")
    return result


def numeric_summary(data):
    lines = ["# UI evidence totals", "", data["revision"], "",
             "| Scope | Exercised on ≥1 | Exercised on all | Runs | Checks | Captured | Reviewed | Approved |",
             "|---|---|---|---|---|---|---|---|"]
    for k, v in data["summary"].items():
        lines.append("| " + " | ".join([k] + [format_measure(m) for m in v["measures"].values()]) + " |")
    lines += ["", "| Scope | Passed | Failed | Blocked | Missing or unavailable | Check failures | Visual issues |",
              "|---|---:|---:|---:|---:|---:|---:|"]
    for k, v in data["summary"].items():
        r = v["cases"]
        lines.append(f'| {k} | {r["pass"]} | {r["fail"]} | {r["blocked"]} | {r["missing"]+r["unavailable"]} | '
                     f'{v["checks"]["fail"]} | {v["visual"]["issue"]} |')
    lines += ["", "| Platform | Commands sent | Bindings sent | Binding cases passed | Pointer targets used | Steps after start |",
              "|---|---|---|---|---|---|"]
    for key, values in data["input_routes"].items():
        lines.append("| " + " | ".join([key] + [format_measure(values[i]) for i in
                     ("command_routes", "bindings_sent", "bindings_passed", "pointer_targets_with_input",
                      "steps_after_start")]) + " |")
    if data["repeat"]:
        lines += ["", "| Repeat | Outcomes | Observations | Pixels | Exact pairs |",
                  "|---|---|---|---|---|"]
        for key, values in data["repeat"]["scopes"].items():
            lines.append("| " + " | ".join([key] + [format_measure(values[i]) for i in
                         ("outcomes", "observations", "pixels", "pairs")]) + " |")
    lines += ["", "Registered interactions " + format_measure(data["coverage"]["registered"]) + ". "
              "Findings documented " + format_measure(data["findings"]["documented"]) + ".", "",
              "Denominators follow the frozen inventory. Failed checks count as executed. "
              "Issue decisions count as reviewed. Only a separate approval counts toward approved.", ""]
    return "\n".join(lines)


def self_test(evidence):
    import copy
    # Mutations exist only in memory. Nothing is written to the evidence set.
    tested = []
    first = next(r for r in evidence.rows.values() if r["steps"] and r["steps"][0]["frame"])
    row = copy.deepcopy(first)
    row["steps"][0]["checks"].clear()
    altered = copy.deepcopy(first)
    altered["status"] = "pass" if first["status"] != "pass" else "fail"
    k = f'{row["display"]}/{row["id"]}/0'
    cp = dict(evidence.points[k], current=False)
    fake = dict(evidence.points[k], review="issue" if evidence.points[k]["review"] == "ok" else "ok")
    calls = [
        ("removed check", lambda: check_status(evidence.cases[row["id"]], row)),
        ("forged status", lambda: check_status(evidence.cases[row["id"]], altered)),
        ("stale review", lambda: check_point(cp, k, row["steps"][0]["frame"], "", evidence.log)),
        ("unsigned decision", lambda: check_point(fake, k, row["steps"][0]["frame"],
                                                   evidence.refs[row["display"], row["id"]]["run"], evidence.log)),
    ]
    for label, probe in calls:
        try:
            probe()
        except ValueError:
            tested.append(label)
        else:
            raise RuntimeError(f"Missed negative control {label}")
    print("Rejected", ", ".join(tested))
    return tested


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--set", dest="runs", action="append", required=True, help="Verified GPUI run, repeat for disjoint runs")
    parser.add_argument("--repeat", action="append", default=[], help="Verified independent replay, same binary and inventory")
    parser.add_argument("--gap", action="append", default=[], metavar="OS=REASON", help="Reason for an unavailable target")
    parser.add_argument("--name", default="coverage", help="Output folder under .ui-lab/reports")
    parser.add_argument("--self-test", action="store_true", help="Inject four omissions and status errors into in-memory copies")
    parser.add_argument("--final", action="store_true", help="Require a complete Windows set, independent run, and mapped findings")
    args = parser.parse_args()
    gaps = {}
    for value in args.gap:
        os_name, _, why = value.partition("=")
        require(why.strip() and os_name in {"windows", "linux"}, "expected OS=REASON")
        gaps[os_name] = why
    registry = inventory.generate()
    evidence = Evidence(registry, journal())
    for run in args.runs:
        evidence.add(run)
    testing = self_test(evidence) if args.self_test else []
    repeated = Evidence(registry)
    for run in args.repeat:
        repeated.add(run, trusted=evidence)
    audit = registry["audit"]
    repeat = compare(evidence, repeated) if args.repeat else None
    scan = rendered.audit(evidence.rows.values(), require_all=args.final)
    pairs = assemble(evidence, gaps)
    groups = {"total": pairs, "windows": [p for p in pairs if p["os"] == "windows"],
              "windows-app": [p for p in pairs if p["os"] == "windows" and not p["native"]],
              "linux": [p for p in pairs if p["os"] == "linux"]}
    for field in ("display", "screen"):
        for value in dict.fromkeys(p[field] for p in pairs):
            groups[f"{field}/{value}"] = [p for p in pairs if p[field] == value]
    summaries = {key: summary(value) for key, value in groups.items()}
    if args.final:
        require(all(p["evidence"] or p["os"] in gaps for p in pairs), "missing pairs without an explicit blocker")
        require(all(p["evidence"] for p in groups["windows"]), "Windows execution incomplete")
        require(repeat and repeat["compared"] == len(evidence.rows), "missing repeat measurements")
        require(all(p["review"] in DECIDED for p in evidence.points.values()), "unreviewed captures")
    exercised = {p["id"] for p in pairs if p["execution"] in COMPLETE}
    guard = inventory.read(inventory.GUARD)
    sites = audit["registrations"]
    keys = audit["bindings"]
    coverage = dict(registered=fraction(len(evidence.cases), guard["scenarios"]["count"]),
                    listed_bindings=fraction(len(keys), guard["bindings"]["count"]),
                    exercised_bindings=fraction(sum(b["case"] in exercised for b in keys), len(keys)),
                    linked_handlers=fraction(len(sites), sum(len(x) for x in inventory.links.mapping().values())),
                    handlers_with_completed_example=fraction(sum(s["case"] in exercised for s in sites), len(sites)),
                    painted_selectors=fraction(len(scan["required"]) - len(scan["missing"]), len(scan["required"])))
    routes, sent = report_paths.links(audit, groups)
    data = dict(schema=1, revision=registry["revision"], seed=registry["seed"],
                registry=f"runs/{args.runs[0]}/registry.json",
                scroll_hosts=audit["scroll_hosts"],
                input_routes=routes,
                coverage=coverage, summary=summaries, runs=evidence.runs, repeat=repeat, gaps=gaps,
                findings=findings(pairs, args.final), rendered=scan, matrix=registry["matrix"], pairs=pairs,
                measured=execution_detail(evidence.rows),
                decisions_sha256=evidence.log[2], rejected_mutations=testing)
    folder = OUT / "reports" / name(args.name)
    folder.mkdir(parents=True, exist_ok=True)
    require(folder.resolve().parent == (OUT / "reports").resolve(), "unexpected output location")
    require(not (folder / "manifest.json").exists(), "sealed report, use a fresh --name")
    inventory.write(folder / "report.json", data, indent=None)
    inventory.write(folder / "summary.json", {k: v for k, v in data.items() if k != "pairs"})
    write_tables(folder, pairs, audit)
    rows(folder, "binding-inputs.tsv", ["os", "screen", "command", "binding", "key", "dispatched",
                                      "case outcome", "frame", "blocker"], sent)
    reference_tables(folder, pairs, audit, evidence, repeated)
    digest = numeric_summary(data)
    (folder / "summary.md").write_text(digest, encoding="utf-8", newline="\n")
    print("\n".join(digest.splitlines()[:9]))
    print(len(evidence.files), "verified PNGs.", folder.relative_to(ROOT).as_posix())
    if repeat:
        print("Exact repeat", format_measure(repeat["pairs"]), "pixels", format_measure(repeat["pixels"]))


if __name__ == "__main__":
    main()
