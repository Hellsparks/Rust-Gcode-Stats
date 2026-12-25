//! The results, and looking up a place in the file.

#[cfg(feature = "serde")]
use serde::Serialize;

/// Where the times come from, best first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize), serde(rename_all = "snake_case"))]
pub enum TimeSource {
    /// The slicer's own time marks through the file (`M73 P`, Cura's `;TIME_ELAPSED:`).
    SlicerMarks,
    /// The slicer's total, spread over the file by move length and speed.
    SlicerTotal,
    /// Move length and speed only. Knows nothing of acceleration, so it runs short.
    #[default]
    MoveSpeeds,
}

/// What a move prints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(Serialize), serde(rename_all = "snake_case"))]
pub enum Feature {
    #[default]
    Other,
    Wall,
    Infill,
    Surface,
    Bridge,
    Support,
    SkirtBrim,
    /// Prime or wipe tower: thrown away.
    WipeTower,
}

/// Why the print stops and waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize), serde(rename_all = "snake_case"))]
pub enum PauseKind {
    Pause,
    /// A manual filament change (`M600`, or the slicer's colour change mark).
    FilamentChange,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize))]
pub struct Pause {
    /// Byte offset of its line.
    pub at: u64,
    pub kind: PauseKind,
    /// Index into [`Stats::layers`]; None before the first layer.
    pub layer: Option<usize>,
    /// Seconds from the start of the print.
    pub seconds: f64,
    /// Tool in use.
    pub tool: usize,
    /// The colour to load, `#rrggbb`, when the slicer names it.
    pub colour: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize))]
pub struct Toolchange {
    /// Byte offset of its line.
    pub at: u64,
    pub from: usize,
    pub to: usize,
    pub layer: Option<usize>,
    pub seconds: f64,
}

/// One tool (toolhead, extruder or filament slot).
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize))]
pub struct ToolUse {
    /// Filament pushed out, mm. Retracts and the primes that undo them cancel.
    pub mm: f64,
    /// None when the file doesn't name a density.
    pub grams: Option<f64>,
    /// Seconds it is the selected tool.
    pub seconds: f64,
    /// Times it is picked up after the print's first tool.
    pub pickups: u32,
    pub retractions: u32,
    /// Bytes of its first and last extrusion. Past `last_use` its heater can go off.
    pub first_use: Option<u64>,
    pub last_use: Option<u64>,
    /// Highest flow its print moves ask for, mm³/s (moves over 1 mm, wipe tower and
    /// start G-code left out).
    pub peak_flow: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize))]
pub struct Layer {
    /// Byte offset where it starts.
    pub start: u64,
    /// Height of its first extrusion, mm.
    pub z: f64,
    pub mm: f64,
    /// `mm` by tool; may be shorter than [`Stats::tools`].
    pub tool_mm: Vec<f64>,
    pub seconds: f64,
    pub toolchanges: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize))]
pub struct FeatureUse {
    pub feature: Feature,
    pub mm: f64,
}

/// Totals up to one byte of the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Checkpoint {
    pub at: u64,
    pub seconds: f64,
    pub tool_mm: Vec<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize))]
pub struct Stats {
    pub bytes: u64,
    /// Length of the print, seconds. Waiting at pauses isn't in it.
    pub seconds: f64,
    pub time_source: TimeSource,
    /// Filament pushed out, mm, by every tool, start G-code included.
    pub mm: f64,
    /// None when a used tool's density is unknown.
    pub grams: Option<f64>,
    /// The slicer's own filament total, mm, by tool. It leaves start G-code purges out.
    pub slicer_mm: Vec<f64>,
    /// Filament used before the first layer (purge line), mm.
    pub start_mm: f64,
    pub tools: Vec<ToolUse>,
    pub layers: Vec<Layer>,
    /// Filament by feature, from the first layer on.
    pub features: Vec<FeatureUse>,
    pub pauses: Vec<Pause>,
    pub toolchanges: Vec<Toolchange>,
    /// Distance the head covers while extruding and while not, mm.
    pub print_distance: f64,
    pub travel_distance: f64,
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) checkpoints: Vec<Checkpoint>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize))]
pub struct NextPause {
    /// Index into [`Stats::pauses`].
    pub index: usize,
    pub seconds_left: f64,
}

/// How far a print is.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize))]
pub struct Snapshot {
    /// Share of the time done, 0–1. This is the one to show as "% done".
    pub time_progress: f64,
    /// Share of the filament used, 0–1.
    pub filament_progress: f64,
    pub seconds: f64,
    pub seconds_left: f64,
    pub mm: f64,
    /// Used so far by tool, mm; one per [`Stats::tools`].
    pub tool_mm: Vec<f64>,
    /// Index into [`Stats::layers`]; None before the first layer.
    pub layer: Option<usize>,
    pub next_pause: Option<NextPause>,
    pub toolchanges_done: usize,
    pub toolchanges_left: usize,
}

impl Stats {
    /// Filament that ends up in the bin: wipe tower plus start G-code purge, mm.
    pub fn waste_mm(&self) -> f64 {
        self.start_mm
            + self
                .features
                .iter()
                .filter(|f| f.feature == Feature::WipeTower)
                .map(|f| f.mm)
                .sum::<f64>()
    }

    /// Where a print is once the printer has read `byte` bytes of the file.
    pub fn at(&self, byte: u64) -> Snapshot {
        let (seconds, tool_mm) = self.interpolate(byte);
        let mm: f64 = tool_mm.iter().sum();
        let done = self.toolchanges.partition_point(|t| t.at < byte);
        let next = self.pauses.partition_point(|p| p.at < byte);
        Snapshot {
            time_progress: share(seconds, self.seconds),
            filament_progress: share(mm, self.mm),
            seconds,
            seconds_left: (self.seconds - seconds).max(0.0),
            mm,
            tool_mm,
            layer: self
                .layers
                .partition_point(|l| l.start < byte)
                .checked_sub(1),
            next_pause: self.pauses.get(next).map(|p| NextPause {
                index: next,
                seconds_left: (p.seconds - seconds).max(0.0),
            }),
            toolchanges_done: done,
            toolchanges_left: self.toolchanges.len() - done,
        }
    }

    fn interpolate(&self, byte: u64) -> (f64, Vec<f64>) {
        let n = self.tools.len();
        let of = |c: &Checkpoint, t: usize| c.tool_mm.get(t).copied().unwrap_or(0.0);
        let i = self.checkpoints.partition_point(|c| c.at <= byte);
        let Some(a) = i.checked_sub(1).and_then(|i| self.checkpoints.get(i)) else {
            return (0.0, vec![0.0; n]);
        };
        let Some(b) = self.checkpoints.get(i) else {
            return (a.seconds, (0..n).map(|t| of(a, t)).collect());
        };
        let f = (byte - a.at) as f64 / (b.at - a.at) as f64;
        (
            a.seconds + (b.seconds - a.seconds) * f,
            (0..n)
                .map(|t| of(a, t) + (of(b, t) - of(a, t)) * f)
                .collect(),
        )
    }
}

fn share(part: f64, whole: f64) -> f64 {
    if whole > 0.0 {
        (part / whole).clamp(0.0, 1.0)
    } else {
        0.0
    }
}
