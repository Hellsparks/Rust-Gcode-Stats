//! What a G-code file will use and how long it takes, and how far a print is in it.
//!
//! [`analyse`] reads a file once. [`Stats`] has the totals and the split per tool,
//! layer and feature; [`Stats::at`] turns the byte a printer has read up to into real
//! progress: time and filament done and left, the next pause, the toolchanges to come.
//!
//! ```
//! let gcode = b";LAYER_CHANGE\nG1 Z0.2 F600\nM83\nG1 X10 E1 F1200\nG1 X20 E3\n";
//! let stats = gcode_stats::analyse(gcode);
//! assert!((stats.mm - 4.0).abs() < 1e-9);
//! let half = stats.at(stats.layers[0].start);
//! assert_eq!(half.mm, 0.0);
//! ```

mod analyse;
mod comments;
mod number;
mod stats;

pub use analyse::analyse;
pub use stats::{
    Feature, FeatureUse, Layer, NextPause, Pause, PauseKind, Snapshot, Stats, TimeSource, ToolUse,
    Toolchange,
};
