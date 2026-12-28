## Everyday UI work

From `goblinscript`, use the GPUI lab with synthetic data. PowerShell examples
below also work with `python -B -X utf8 ui_lab` in place of `.\lab`.

```powershell
.\lab list
.\lab inspect crop
.\lab inspect crop --size 960x640 --do "click:play click:shot+"
.\lab snapshot crop --name before --size 960x640 --do "click:play click:shot+"
# Edit the application, then replay the saved size, language and inputs.
.\lab compare crop --against before
.\lab list crop
.\lab check crop
.\lab check crop.layout crop.last.loop
```

Open the printed PNGs. Use the painted selectors from `inspect` with `click:`,
`hover:`, `press:`, `drag:` and `release:`. Coordinates are fractions of a
control, as in `press:scrub:.2`. Try `key:ctrl-z`, `wait:500` or `--lang zh-CN`.
On Windows, try `--display portable` for a fixed 1× scale if desktop DPI differs.
Each command starts fresh. Cargo builds automatically. Use a new snapshot
name per baseline. Local PNGs and replay inputs live in `target/ui-lab/`.

`check` runs each test on its first local profile and saves only failures.
Failures and blocks exit nonzero. Use `--display min` or `--display dpi200`
to filter by profile. Ordinary work needs no inventory updates.

Only for a full audit, run `python -B -X utf8 ui_lab/inventory.py --self-test`
then `cargo run --locked --features ui-lab -- --lab UNIQUE_NAME`. Use a fresh
name and preserve existing evidence in `.ui-lab/`.
