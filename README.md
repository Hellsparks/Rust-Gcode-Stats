# gcode-stats

What a G-code file will use, how long it takes, and how far a print really is.
Rust, no dependencies (optional `serde`).

Printers tend to report progress as bytes read out of file size. This reads the file
once and turns that byte position into real time and filament.

```rust
let stats = gcode_stats::analyse(&std::fs::read("part.gcode")?);
let now = stats.at(file_position); // Klipper: virtual_sdcard.file_position

now.time_progress;     // show this as "% done"
now.seconds_left;
now.next_pause;        // which one, and seconds until it
now.toolchanges_left;
now.tool_mm;           // filament used so far, per toolhead
```

## What you get

| | |
|---|---|
| **Print** | seconds, filament mm and grams, waste (wipe tower + start purge), print and travel distance |
| **Per tool** | mm, grams, seconds selected, pickups, retractions, first and last use, peak flow |
| **Per layer** | byte it starts at, height, mm in total and per tool, seconds, toolchanges |
| **Per feature** | mm in walls, infill, surfaces, bridges, support, skirt/brim, wipe tower |
| **Pauses** | byte, layer, time, tool, kind (pause or filament change), colour to load |
| **Toolchanges** | byte, layer, time, from, to |

## Where time comes from

`time_source` says which, best first:

1. `SlicerMarks`: the slicer's own marks in the file (`M73 P`, Cura's `;TIME_ELAPSED:`),
   with move lengths and speeds filling in between them.
2. `SlicerTotal`: the slicer's total, spread by move lengths and speeds.
3. `MoveSpeeds`: lengths and speeds only. No acceleration, so it runs short.

Toolchange time is only in there if the slicer counted it: set the tool change time in
the slicer's printer settings. Heating and `PRINT_START` macros aren't in the file.

## Good to know

- Filament is what goes past the furthest point the extruder has been, so a retract
  and its prime cancel out.
- Totals include purges in start G-code. `slicer_mm` is the slicer's own figure, which
  leaves them out.
- Toolchanges: `T<n>`, `SELECT_TOOL T=<n>` and `ACTIVATE_EXTRUDER`. Changes hidden
  inside other macros can't be seen.
- Pauses: `PAUSE`, `M0`, `M1`, `M25`, `M226`, `M600`, `M601`, `M400 U1`, and the slicers'
  pause and colour change comments.
- `.gcode.3mf` and `.bgcode` have to be unpacked to text first.

## Try it

```
cargo run --release --example stats -- part.gcode
```

## Licence

MIT, see `LICENSE`.
