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

Crop out the relevant area of each PNG before inspection. Use the painted
selectors from `inspect` with `click:`, `hover:`, `press:`, `drag:` and
`release:`. Coordinates are fractions of a control, as in `press:scrub:.2`.
Try `key:ctrl-z`, `wait:500` or `--lang zh-CN`.
On Windows, try `--display portable` for a fixed 1× scale if desktop DPI differs.
Each command starts fresh. Cargo builds automatically. Use a new snapshot
name per baseline. Local PNGs and replay inputs live in `target/ui-lab/`.

`check` runs each test on its first local profile and saves only failures.
Failures and blocks exit nonzero. Use `--display min` or `--display dpi200`
to filter by profile. Ordinary work needs no inventory updates.

Only for a full audit, run `python -B -X utf8 ui_lab/inventory.py --self-test`
then `cargo run --locked --features ui-lab -- --lab UNIQUE_NAME`. Use a fresh
name and preserve existing evidence in `.ui-lab/`.

## Visual verification

Never call a UI change verified without looking at its rendered output.

- Crop out the control or region under review first. Include enough of the
  neighboring UI to see edges, shadows, gaps and clipping. For a dropdown,
  include both the key and the whole open list.
- Open and inspect the crop at 2-4x with nearest-neighbor scaling. Use a
  full-window screenshot only for context. Never judge detail from it or
  change the display scale just to see detail.
- Capture every state the change touches: rest, hover, pressed, open, selected,
  disabled. Use `press:` without `release:` for the pressed state.
- Measure edges and gaps from the pixels, not by eye. Check `desk`, `dpi125`,
  `dpi150`, `dpi200` and `uhd`, since fractional scales round differently.
- Check every screen that uses the component. The model list opens downward in
  Edit and upward in Videos.
- The lab draws at least twice before it captures, so a PNG cannot show a wrong
  first frame. For jumps and flicker, log the bounds per frame, then remove
  the log.
- Fix what you find and capture again. Report anything you could not verify.
