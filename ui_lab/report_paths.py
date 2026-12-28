"""Independent indexes of the GPUI inputs observed for registered routes."""
import collections
import json

from report_checks import fraction, require


def key_trace(key, dispatched, closed):
    """After immediate close there is no GPUI window to receive key-up."""
    flags = {}
    for prefix, field in (("ctrl-", "control"), ("alt-", "alt"), ("shift-", "shift")):
        flags[field] = key.startswith(prefix)
        key = key.removeprefix(prefix)
    flags.update(platform=False, function=False)
    expected = ("Down",) if closed else ("Down", "Up")
    return (len(dispatched) == len(expected) and
            all(event.startswith("Key" + direction + "(")
                and f"key: {json.dumps(key)}," in event
                and all(f"{m}: {str(value).lower()}" in event for m, value in flags.items())
                for direction, event in zip(expected, dispatched)))


def links(audit, groups):
    routes, aggregate = [], {}
    for os_name in ("windows", "linux"):
        pairs = groups[os_name]
        seen = collections.defaultdict(list)
        for p in pairs:
            seen[p["id"]].append(p)
        key_count, key_pass = 0, 0
        commands = set()
        for b in audit["bindings"]:
            found, passed = False, False
            for pair in seen[b["case"]]:
                step = pair["steps"][-1]
                require(step["input"] == "key:" + b["key"], f'no terminal binding at {step["key"]}')
                if step["executed"]:
                    closed = any(q["field"] == "closed" and q["observed"] is True for q in step["checks"])
                    require(key_trace(b["key"], step["dispatched"], closed), f'wrong GPUI keystroke at {step["key"]}')
                    commands.add((b["screen"], b["command"]))
                    found = True
                    passed |= pair["execution"] == "pass"
                routes.append([os_name, b["screen"], b["command"], b["key"], step["key"],
                               step["executed"], pair["execution"], step["frame"], pair["reason"]])
            key_count += found
            key_pass += passed
        live = set()
        applicable = set()
        for key, entries in audit["pointers"].items():
            for case, step, action in entries:
                for p in seen[case]:
                    applicable.add(key)
                    if p["steps"][step]["executed"]:
                        live.add(key)
        dispatched, typed = 0, 0
        for p in pairs:
            for s in p["steps"]:
                if s["input"] != "start":
                    typed += 1
                    dispatched += s["executed"]
        aggregate[os_name] = dict(
            command_routes=fraction(len(commands), sum(audit["commands"].values())),
            bindings_sent=fraction(key_count, len(audit["bindings"])),
            bindings_passed=fraction(key_pass, len(audit["bindings"])),
            pointer_targets_with_input=fraction(len(live), len(applicable)),
            targets_without_input=sorted(applicable - live),
            steps_after_start=fraction(dispatched, typed),
        )
    return aggregate, routes


def cases(pairs):
    """Return one line per stable ID, keeping missing and blocked profiles in the list."""
    by_id = collections.defaultdict(list)
    for p in pairs:
        by_id[p["id"]].append(p)
    for identity, group in by_id.items():
        first = group[0]
        yield [identity, first["screen"], first["source"], first["entry"], first["fixture"],
               first["precondition"], first["expected"], len(group),
               *[",".join(p["display"] for p in group if p["execution"] == status)
                 for status in ("pass", "fail", "blocked", "unavailable", "missing")]]
