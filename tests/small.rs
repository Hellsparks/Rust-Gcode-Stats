use gcode_stats::{analyse, PauseKind, TimeSource};

#[test]
fn retract_and_prime_cancel() {
    let s = analyse(b"M83\nG1 Z0.2\nG1 X10 E1 F600\nG1 E-2\nG1 X20\nG1 E2\nG1 X30 E1\n");
    assert!((s.mm - 2.0).abs() < 1e-9);
    assert_eq!(s.tools[0].retractions, 1);
}

#[test]
fn absolute_extrusion_with_resets() {
    let s = analyse(b"M82\nG1 Z0.2\nG1 X10 E5\nG92 E0\nG1 X20 E3\n");
    assert!((s.mm - 8.0).abs() < 1e-9);
}

#[test]
fn stealthchanger_style_tool_selection() {
    let s = analyse(
        b"M83\nPRINT_START TOOL=1\nT1\n;LAYER_CHANGE\nG1 Z0.2\nG1 X10 E1\nT0\nG1 X20 E2\n\
          SELECT_TOOL T=1\nG1 X30 E1\nACTIVATE_EXTRUDER EXTRUDER=extruder\nG1 X40 E1\nT0\n",
    );
    // The first T1 only picks the starting tool, the last T0 is already in place.
    let changes: Vec<_> = s.toolchanges.iter().map(|t| (t.from, t.to)).collect();
    assert_eq!(changes, [(1, 0), (0, 1), (1, 0)]);
    assert!((s.tools[0].mm - 3.0).abs() < 1e-9 && (s.tools[1].mm - 2.0).abs() < 1e-9);
    assert_eq!((s.tools[0].pickups, s.tools[1].pickups), (2, 1));
    assert_eq!(s.layers[0].toolchanges, 3);
}

#[test]
fn bambu_codes_are_not_tools() {
    let s = analyse(b"M83\nT0\nG1 X10 E1\nT1000\nG1 X20 E1\nT255\n");
    assert_eq!((s.tools.len(), s.toolchanges.len()), (1, 0));
}

#[test]
fn every_kind_of_pause() {
    let g = b"M83\nG1 X1 E1\n;PAUSE_PRINT\nPAUSE\nG1 X2 E1\nM601\nG1 X3 E1\nM400 U1\nG1 X4 E1\n\
              M400\nM600\nG1 X5 E1\n; machine_pause_gcode = PAUSE\n";
    let s = analyse(g);
    let kinds: Vec<_> = s.pauses.iter().map(|p| p.kind).collect();
    use PauseKind::*;
    assert_eq!(kinds, [Pause, Pause, Pause, FilamentChange]);
}

#[test]
fn slicer_marks_set_the_clock() {
    // The same move twice, but the slicer says the first takes three quarters of it.
    let g = b"; estimated printing time (normal mode) = 1m 40s\nM73 P0 R2\nM83\nG1 X10 E1 F600\n\
              M73 P75 R1\nG1 X20 E1\nM73 P100 R0\n";
    let s = analyse(g);
    assert_eq!((s.seconds, s.time_source), (100.0, TimeSource::SlicerMarks));
    let mark = g.windows(7).position(|w| w == b"M73 P75").unwrap() as u64;
    let a = s.at(mark);
    assert!((a.time_progress - 0.75).abs() < 0.02, "{}", a.time_progress);
    assert!((a.filament_progress - 0.5).abs() < 0.02);
}

#[test]
fn cura_layers_and_times() {
    let s = analyse(
        b";TIME:100\nM83\n;LAYER:0\nG1 Z0.2\nG1 X10 E1\n;TIME_ELAPSED:80\n;LAYER:1\nG1 Z0.4\nG1 X0 E1\n;TIME_ELAPSED:100\n",
    );
    assert_eq!(s.time_source, TimeSource::SlicerMarks);
    assert!((s.layers[0].seconds - 80.0).abs() < 1.0, "{:?}", s.layers);
    assert_eq!(s.layers[1].z, 0.4);
}

#[test]
fn half_circle_distance() {
    for arc in ["G2 X20 Y0 I10 J0 E1", "G3 X20 Y0 R10 E1"] {
        let s = analyse(format!("M83\n{arc}\n").as_bytes());
        assert!((s.print_distance - 10.0 * std::f64::consts::PI).abs() < 1e-6);
    }
}

#[test]
fn odd_input_does_not_panic() {
    for g in [
        &b""[..],
        b"\n\n",
        b"T",
        b"G",
        b"M73 P",
        b"G1 X E F0\n",
        b";LAYER_CHANGE",
        b"\xff\xfe;\xff",
    ] {
        let s = analyse(g);
        let _ = (s.at(0), s.at(u64::MAX));
    }
}
