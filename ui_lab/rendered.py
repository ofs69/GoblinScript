"""Reconcile GPUI paint observations against the independently listed controls."""
import re
from collections import Counter
import json

import links
from spec import ROOT

HOSTS = {"root", "scene", "grip", "about", "options", "card", "rack", "speed", "travel", "near", "past-edge", "no-3d"}
for group in links.CHOICES.values():
    HOSTS.update(group)
HOSTS.update({"playing", "picks", "model-list"})
HOSTS.update(links.NUMBERS)
HOSTS.update("n-" + key[2:] for key in links.POINTER["knobs"].split() if key.startswith("k-"))
HOSTS.update("k-" + key for key in (*links.PICKS, *links.NUMBERS, "model"))
REQUIRED = set(" ".join(links.POINTER.values()).split())
LITERAL = {key for key in REQUIRED if not key.startswith("@")}
TRANSLATIONS = {
    lang.stem: {catalog[key[1:]]: key for key in REQUIRED if key.startswith("@")}
    for lang in (ROOT / "languages").glob("*.json")
    for catalog in [json.loads(lang.read_text(encoding="utf-8-sig"))]
}


def family(key, state):
    """IDs generated from actual row data stay bounded by their fixtures."""
    if key in HOSTS or (key in LITERAL and not key.isdigit()):
        return key
    translation = TRANSLATIONS[state["lang"]].get(key)
    if translation:
        return translation
    screen = state["place"]
    if re.fullmatch(r"[0-9]+", key):
        i = int(key)
        if screen == "den" and i < state["den"]["rows"]:
            return "den.row"
        if screen == "board" and i in state["queue"]["ids"]:
            return "board.job"
        if screen == "bench" and i < (state["bench"]["actions"] or 0):
            return "bench.point"
        if screen == "crop" and i < len(state["crop"]["rects"]):
            return "crop.shot"
    # The long model menu fixture has twelve entries, including Atlas and Birch.
    if screen in ("den", "bench") and re.fullmatch(r"(favorite|model)-\d+", key) and int(key.split("-")[1]) < 12:
        return "picker." + key.partition("-")[0]
    if screen == "den" and re.fullmatch(r"(drop|held)-\d+", key) and int(key[5:]) < state["den"]["held"]:
        return "den." + key.partition("-")[0]
    if screen == "den" and re.fullmatch(r"pick-\d+", key) and int(key[5:]) < state["den"]["rows"]:
        return "den.pick"
    if screen == "den" and re.fullmatch("crumb-[0-3]", key):
        return "den.crumb"
    if screen == "board":
        if re.fullmatch(r"speed-\d+", key) and int(key[6:]) < state["queue"]["n"]:
            return "board.speed"
        if re.fullmatch(r"sign-\d+", key) and int(key[5:]) < state["queue"]["n"]:
            return "board.sign"
        if re.fullmatch(r"do-\d+", key) and int(key[3:]) < state["queue"]["n"]:
            return "board.do"
    if state.get("root", {}).get("files") and re.fullmatch(r"(go|name)-[0-3]-[0-9a-f]{16}", key):
        return "files." + key.partition("-")[0]
    raise ValueError(f"unregistered painted selector {key!r} in {screen}")


def audit(results, require_all=True):
    counts, ids, first = Counter(), set(), {}
    for case in results:
        for i, step in enumerate(case["steps"]):
            if not step["frame"]:
                continue
            state = step["state"]
            location = f'{case["display"]}/{case["id"]}/{i}'
            for key, rect in step["bounds"].items():
                try:
                    group = family(key, state)
                except ValueError as exc:
                    raise ValueError(f"{location} {exc}") from exc
                if len(rect) != 8 or min(rect[2:4]) < 0:
                    raise ValueError(f"{location} invalid bounds {key}")
                first.setdefault(group, location)
                counts[group] += 1
                ids.add(key)
    missing = sorted(REQUIRED - ids - set(counts))
    if require_all and missing:
        raise ValueError(f"controls never painted {missing}")
    return dict(observations=counts.total(), distinct=len(ids), families=counts,
                examples=first, required=sorted(REQUIRED), missing=missing)
