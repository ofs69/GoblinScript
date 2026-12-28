"""Package or verify explicit full-book notes. Only the GPUI reviewer writes decisions."""
import argparse
import json

from inventory import read
from report_checks import file_hash, name, require
from spec import OUT


def ballot(run, reviewer):
    """Check the page bytes the reviewer saw before copying a page signature."""
    require(reviewer.strip(), "Missing reviewer")
    directory = OUT / "runs" / run / "sheets"
    pages = read(directory / "index.json")
    source = OUT / "annotations" / (run + "-notes.jsonl")
    notes = sorted((json.loads(s) for s in source.read_text(encoding="utf-8-sig").splitlines()),
                   key=lambda row: row["page"])
    require(pages and [r["page"] for r in notes] == list(range(1, len(pages) + 1)),
            "Need one explicit submission per GPUI page")
    keys = set()
    for page, row in zip(pages, notes):
        i = row["page"]
        path = directory / f"{i:03}.png"
        require(page["page"] == i and page["image"] == path.name and
                file_hash(path) == row.pop("sha").lower(), f"Different review page {i}")
        row["signature"] = page["signature"]
        require(set(row) == {"page", "signature", "marks", "exceptions"}, f"Wrong fields at page {i}")
        require(len(page["tiles"]) == len(row["marks"]), f"Need one explicit decision per tile at page {i}")
        local = [k for tile in page["tiles"] for k in tile["keys"]]
        require(len(local) == len(set(local)) and keys.isdisjoint(local), f"Duplicate key at page {i}")
        require(row["exceptions"].keys() <= set(local), f"Unknown exception on page {i}")
        for action, note in [*row["marks"], *row["exceptions"].values()]:
            require(action in {"ok", "issue"} and isinstance(note, str) and note.strip(),
                    f"Missing or incomplete decision on page {i}")
        keys.update(local)
    print(f"{len(notes)} pages covering {len(keys)} checkpoints")
    return dict(run=run, reviewer=reviewer, pages=notes)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run", required=True, help="Name of the GPUI run with sheets and RUN-notes.jsonl")
    parser.add_argument("--reviewer", required=True, help="Author of the supplied decisions")
    parser.add_argument("--write", action="store_true", help="Create RUN-review.json, default verifies an existing one")
    args = parser.parse_args()
    run = name(args.run)
    path = OUT / "annotations" / (run + "-review.json")
    package = ballot(run, args.reviewer)
    if args.write:
        with path.open("x", encoding="utf-8", newline="\n") as f:
            json.dump(package, f, ensure_ascii=False, indent=2)
            f.write("\n")
        print("Created", path.name)
    else:
        require(read(path) == package, "Existing ballot differs from the notes or book")
        print("Verified", path.name)


if __name__ == "__main__":
    main()
