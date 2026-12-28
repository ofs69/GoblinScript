"""Seal or check local UI evidence after GPUI verification and reporting."""
import argparse
import hashlib
import json
from pathlib import Path

from spec import OUT


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def within(path):
    if not path.resolve().is_relative_to(OUT.resolve()):
        raise ValueError(f"Outside the evidence store: {path}")
    return path


def sources(folder, additional):
    """Include evidence referenced by this report. Omit other runs and disposable settings."""
    files = set()
    for file in folder.iterdir():
        if file.suffix in {".tsv", ".json", ".md"} and file.name != "manifest.json":
            files.add(file)
    report = read(folder / "summary.json")
    runs = {**report["runs"], **(report["repeat"] or {}).get("repeats", {})}
    if len({r["registry_sha256"] for r in runs.values()}) != 1:
        raise ValueError("Conflicting primary inventories")
    expected = {}
    log = OUT / "decisions/events.jsonl"
    if log.exists():
        files.add(log)
        expected[log] = report["decisions_sha256"]
    elif report["decisions_sha256"] != hashlib.sha256(b"").hexdigest():
        raise ValueError("Missing review journal")
    for run in additional:
        if not run or not all(c.isascii() and (c.isalnum() or c in "_-") for c in run):
            raise ValueError("Use a single calibration run name")
        directory = within(OUT / "runs" / run)
        meta, verification = read(directory / "run.json"), read(directory / "verified.json")
        if run in runs or run != verification["run"] or meta["revision"] != report["revision"]:
            raise ValueError(f"Unverified or duplicate calibration {run}")
        runs[run] = {**meta, "results_sha256": verification["results_sha256"]}
    for run in runs:
        directory = within(OUT / "runs" / run)
        files.update(directory / f for f in ("registry.json", "results.jsonl", "run.json", "verified.json"))
        for suffix in ("-review.json", "-notes.jsonl", "-draft-edits.jsonl"):
            ballot = OUT / "annotations" / f"{run}{suffix}"
            if ballot.is_file():
                files.add(ballot)
        files.update((OUT / "annotations").glob(f"{run}-amend-*.json"))
        for group in ("comparisons", "sheets", "review-test", *(f"against-{other}" for other in runs)):
            for f in within(directory / group).glob("*"):
                if f.suffix in {".json", ".png"}:
                    files.add(f)
        verified = read(directory / "verified.json")
        for frame, hash_string in verified["png_sha256"].items():
            files.add(OUT / frame)
            expected[OUT / frame] = hash_string
        expected[directory / "results.jsonl"] = runs[run]["results_sha256"]
        expected[directory / "registry.json"] = runs[run]["registry_sha256"]
    return files, expected


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--name", default="coverage", help="Report folder, relative to .ui-lab/reports")
    parser.add_argument("--seal", action="store_true", help="Create a new manifest after running report.py")
    parser.add_argument("--include-run", action="append", default=[], metavar="RUN",
                        help="Also seal evidence of a separate verified calibration, without counting it")
    args = parser.parse_args()
    if not args.name or not all(c.isascii() and (c.isalnum() or c in "_-") for c in args.name):
        parser.error("Use a single report name")
    folder = within(OUT / "reports" / args.name)
    manifest = within(folder / "manifest.json")
    if args.seal:
        files, known = sources(folder, args.include_run)
        snapshot = {}
        for file in sorted(files):
            actual = digest(within(file))
            if actual != known.get(file, actual):
                raise ValueError(f"Evidence changed after verification: {file}")
            snapshot[file.relative_to(OUT).as_posix()] = actual
        with manifest.open("x", encoding="utf-8", newline="\n") as f:
            json.dump(snapshot, f, sort_keys=True, indent=2)
            f.write("\n")
        print(f"Sealed {len(snapshot)} files")
    else:
        if args.include_run:
            parser.error("--include-run is only used when sealing")
        snapshot = read(manifest)
        if not snapshot or not isinstance(snapshot, dict):
            raise ValueError("Empty manifest")
        bad = []
        for name, want in snapshot.items():
            path = within(OUT / Path(name))
            if not path.is_file() or digest(path) != want:
                bad.append(name)
        if bad:
            raise ValueError(f"{len(bad)} changed or missing files: {bad[:10]}")
        print(f"Verified {len(snapshot)}/{len(snapshot)} files")
    print("Manifest SHA-256", digest(manifest))


if __name__ == "__main__":
    main()
