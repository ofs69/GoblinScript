"""Negative integration checks for the GPUI lab's page importer, using a calibration run."""
import argparse
import copy
import subprocess
import sys

from inventory import read, write
from report_checks import journal, name, require
from spec import ROOT, OUT


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run", required=True, help="Small verified review-test run with --sheets")
    args = parser.parse_args()
    run = name(args.run)
    directory = OUT / "runs" / run
    require((directory / "review-test/reopen.png").is_file(), "use a reviewer calibration set")
    require(read(directory / "verified.json")["run"] == run, "verify the calibration first")
    page = read(directory / "sheets/index.json")[0]
    marks = [["pending", "negative control"] for _ in page["tiles"]]
    template = dict(page=page["page"], signature=page["signature"], marks=marks)
    missing = copy.deepcopy(template)
    missing["marks"].pop()
    approve = copy.deepcopy(template)
    approve["marks"][0][0] = "approve"
    blank = copy.deepcopy(template)
    blank["marks"][-1][1] = " "
    outside = dict(template, exceptions={"unknown/control/0": ["pending", "negative control"]})
    bad = [
        ("missing_mark", [missing], "each tile needs its own decision"),
        ("stale", [dict(template, signature="changed")], "page 1 has changed"),
        ("approval", [approve], "missing decision or annotation"),
        ("outside", [outside], "exception outside selected page"),
        ("blank", [blank], "missing decision or annotation"),
        ("duplicate", [template, template], "bad or repeated page"),
    ]
    exe = ROOT / "target/debug" / ("goblinscript.exe" if sys.platform == "win32" else "goblinscript")
    before = journal()[2]
    (OUT / "annotations").mkdir(exist_ok=True)
    for label, pages, message in bad:
        stem = f"reject_{run}_{label}"
        target = OUT / "annotations" / (stem + ".json")
        require(not target.exists(), "Use a fresh calibration run")
        write(target, dict(run=run, reviewer="importer negative test", pages=pages))
        proc = subprocess.run([exe, "--lab", run, "--record", stem], cwd=ROOT, timeout=60, capture_output=True,
                              text=True, encoding="utf-8")
        require(journal()[2] == before, f"{label} changed the decision journal")
        require(proc.returncode == 1 and message in proc.stderr, f"unexpected result for {label}: {proc.stderr}")
        print("Rejected", label)


if __name__ == "__main__":
    main()
