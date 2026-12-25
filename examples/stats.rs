//! `cargo run --release --example stats -- file.gcode…`

use std::time::Instant;

fn main() {
    for path in std::env::args().skip(1) {
        let gcode = match std::fs::read(&path) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("{path}: {e}");
                continue;
            }
        };
        let t = Instant::now();
        let s = gcode_stats::analyse(&gcode);
        let took = t.elapsed();
        println!(
            "\n{path} ({:.1} MB, read in {took:.1?})",
            gcode.len() as f64 / 1e6
        );
        println!("  time        {:.0} s ({:?})", s.seconds, s.time_source);
        println!(
            "  filament    {:.2} mm, {:?} g (slicer: {:?} mm)",
            s.mm, s.grams, s.slicer_mm
        );
        println!(
            "  waste       {:.1} mm, start purge {:.1} mm",
            s.waste_mm(),
            s.start_mm
        );
        println!("  layers      {}", s.layers.len());
        println!("  toolchanges {}", s.toolchanges.len());
        println!(
            "  distance    {:.0} mm printing, {:.0} mm travel",
            s.print_distance, s.travel_distance
        );
        for (i, t) in s.tools.iter().enumerate() {
            println!(
                "  T{i}: {:.2} mm, {:.0} s, {} pickups, {} retractions, peak {:.1} mm3/s",
                t.mm, t.seconds, t.pickups, t.retractions, t.peak_flow
            );
        }
        for f in &s.features {
            println!("  {:?}: {:.1} mm", f.feature, f.mm);
        }
        for p in &s.pauses {
            println!(
                "  {:?} at {:.0} s, layer {:?}, {:?}",
                p.kind, p.seconds, p.layer, p.colour
            );
        }
        for pct in [10, 25, 50, 75, 90] {
            let a = s.at(s.bytes * pct / 100);
            println!(
                "  {pct}% of the bytes = {:.1}% time, {:.1}% filament, next pause {:?}",
                a.time_progress * 100.0,
                a.filament_progress * 100.0,
                a.next_pause.map(|p| p.seconds_left.round())
            );
        }
    }
}
