//! Real slicer output, checked against what the slicer itself says.

use gcode_stats::{analyse, PauseKind, Stats, TimeSource};

fn read(name: &str) -> Stats {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    analyse(&std::fs::read(path).expect("fixture"))
}

/// Each view of the same filament and time adds up to the same total.
fn adds_up(s: &Stats) {
    let layers: f64 = s.layers.iter().map(|l| l.mm).sum();
    let features: f64 = s.features.iter().map(|f| f.mm).sum();
    let tools: f64 = s.tools.iter().map(|t| t.seconds).sum();
    assert!((layers + s.start_mm - s.mm).abs() < 1e-6);
    assert!((features - layers).abs() < 1e-6);
    assert!((tools - s.seconds).abs() < 1e-6);
    let (mut time, mut mm) = (0.0, 0.0);
    for byte in (0..=s.bytes).step_by(97) {
        let a = s.at(byte);
        assert!(a.time_progress >= time && a.filament_progress >= mm - 1e-12);
        (time, mm) = (a.time_progress, a.filament_progress);
    }
    let end = s.at(s.bytes);
    assert!((end.time_progress - 1.0).abs() < 1e-9 && (end.filament_progress - 1.0).abs() < 1e-9);
}

#[test]
fn filament_changes() {
    let s = read("prusaslicer_2.9.7_m600.gcode");
    adds_up(&s);
    assert!((s.mm - 1493.99).abs() < 0.01, "{}", s.mm);
    assert!((s.grams.unwrap_or_default() - 4.46).abs() < 0.01);
    assert_eq!(s.seconds, 831.0);
    assert_eq!(s.time_source, TimeSource::SlicerTotal);
    // The comment and its M600 are one pause.
    assert_eq!(s.pauses.len(), 2);
    assert!(s.pauses.iter().all(|p| p.kind == PauseKind::FilamentChange));
    assert_eq!(s.pauses[1].colour.as_deref(), Some("#1f8a8a"));
    let next = s.at(s.pauses[0].at + 100).next_pause.expect("second pause");
    assert_eq!(next.index, 1);
}

#[test]
fn two_toolheads() {
    let s = read("prusaslicer_2.9.7_2tool.gcode");
    adds_up(&s);
    // "; filament used [mm] = 1501.27, 1483.14", "; total toolchanges = 66"
    assert!((s.tools[0].mm - 1501.27).abs() < 0.01);
    assert!((s.tools[1].mm - 1483.14).abs() < 0.01);
    assert_eq!(s.toolchanges.len(), 66);
    let a = s.at(s.toolchanges[10].at);
    assert_eq!((a.toolchanges_done, a.toolchanges_left), (10, 56));
}

#[test]
fn one_nozzle_with_a_wipe_tower() {
    let s = read("prusaslicer_2.9.7_mmu2.gcode");
    adds_up(&s);
    // The slicer leaves some of the unload ramming out: within 1 %.
    for (t, slicer) in s.tools.iter().zip([3924.74, 3874.51]) {
        assert!((t.mm / slicer - 1.0).abs() < 0.01, "{} {slicer}", t.mm);
    }
    assert!(s.waste_mm() > 4000.0 && s.waste_mm() < s.mm);
}
