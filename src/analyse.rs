//! One pass over the file.

use std::f64::consts::{PI, TAU};

use crate::comments::{self, Comment};
use crate::number;
use crate::stats::Checkpoint;
use crate::{Feature, FeatureUse, Layer, Pause, PauseKind, Stats, TimeSource, ToolUse, Toolchange};

const DEFAULT_DIAMETER: f64 = 1.75;
/// Speed until the file sets one, mm/s.
const DEFAULT_SPEED: f64 = 25.0;
/// Tool numbers from here on are Bambu's own codes (`T255`, `T1000`), not tools.
const MAX_TOOLS: u32 = 64;
/// A pause comment and the command under it are one pause when this close, in bytes.
const SAME_PAUSE: u64 = 400;
/// Heights closer than this are one layer (files without layer comments).
const LAYER_EPS: f64 = 0.002;

/// Reads a whole G-code file. Never fails: lines it doesn't understand are skipped.
pub fn analyse(src: &[u8]) -> Stats {
    let mut p = Pass::new(src.len() as u64);
    let mut pos = 0usize;
    while pos < src.len() {
        let end = src[pos..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(src.len(), |n| pos + n);
        p.line(&src[pos..end], pos as u64);
        pos = end + 1;
    }
    p.finish()
}

/// Extruder position of a tool, and the furthest it has been: only what goes past
/// that is new plastic, so a retract and its prime cancel, across toolchanges too.
#[derive(Clone, Copy, Default)]
struct Drive {
    now: f64,
    furthest: f64,
    retracted: bool,
    /// Highest mm of filament per second asked for.
    peak: f64,
}

/// A point where the slicer says how long the print has run.
struct Anchor {
    at: u64,
    raw: f64,
    seconds: f64,
}

struct Pass {
    out: Stats,
    pos: [f64; 3],
    e: f64,
    speed: f64,
    absolute: bool,
    absolute_e: bool,
    unit: f64,
    tool: usize,
    feature: Feature,
    drives: Vec<Drive>,
    feature_mm: [f64; 8],
    /// Seconds from move lengths and speeds alone.
    raw: f64,
    /// The file marks its layers, so heights don't.
    layer_comments: bool,
    /// Moves since the last checkpoint go in a new one at this byte.
    next_checkpoint: u64,
    step: u64,
    percents: Vec<(u64, f64, f64)>,
    elapsed: Vec<(u64, f64, f64)>,
    total: Option<f64>,
    /// First `M73 R`, minutes.
    remaining: Option<f64>,
    density: Vec<f64>,
    diameter: Vec<f64>,
}

impl Pass {
    fn new(bytes: u64) -> Pass {
        Pass {
            out: Stats {
                bytes,
                checkpoints: vec![Checkpoint::default()],
                ..Stats::default()
            },
            pos: [0.0; 3],
            e: 0.0,
            speed: DEFAULT_SPEED,
            absolute: true,
            absolute_e: true,
            unit: 1.0,
            tool: 0,
            feature: Feature::Other,
            drives: Vec::new(),
            feature_mm: [0.0; 8],
            raw: 0.0,
            layer_comments: false,
            next_checkpoint: 0,
            step: (bytes / 4096).max(64),
            percents: Vec::new(),
            elapsed: Vec::new(),
            total: None,
            remaining: None,
            density: Vec::new(),
            diameter: Vec::new(),
        }
    }

    fn line(&mut self, raw: &[u8], at: u64) {
        let line = raw.trim_ascii();
        let Some(&first) = line.first() else { return };
        if at >= self.next_checkpoint {
            self.checkpoint(at);
        }
        match first {
            b';' => self.comment(&line[1..], at),
            b'G' | b'g' => self.g(line, at),
            b'M' | b'm' => self.m(line, at),
            b'T' | b't' => {
                if let Some(n) = whole(&line[1..]) {
                    self.select(n, at);
                }
            }
            b'P' | b'p' | b'A' | b'a' | b'S' | b's' => self.named(line, at),
            _ => {}
        }
    }

    /// Klipper commands by name.
    fn named(&mut self, line: &[u8], at: u64) {
        let text = line.split(|&b| b == b';').next().unwrap_or_default();
        let mut words = text
            .split(u8::is_ascii_whitespace)
            .filter(|w| !w.is_empty());
        let Some(name) = words.next() else { return };
        if name.eq_ignore_ascii_case(b"PAUSE") {
            self.pause(at, PauseKind::Pause, None);
        } else if name.eq_ignore_ascii_case(b"SELECT_TOOL") {
            let n = words.find_map(|w| value(w, b"T=").and_then(whole));
            if let Some(n) = n {
                self.select(n, at);
            }
        } else if name.eq_ignore_ascii_case(b"ACTIVATE_EXTRUDER") {
            // `extruder` is the first, `extruder1` the second.
            let n = words.find_map(|w| {
                let rest = value(value(w, b"EXTRUDER=")?, b"extruder")?;
                if rest.is_empty() {
                    Some(0)
                } else {
                    whole(rest)
                }
            });
            if let Some(n) = n {
                self.select(n, at);
            }
        }
    }

    fn comment(&mut self, c: &[u8], at: u64) {
        match comments::read(c) {
            Some(Comment::Layer) => {
                if !self.layer_comments {
                    // Anything taken for a layer so far was start G-code.
                    self.layer_comments = true;
                    self.out.layers.clear();
                    self.feature_mm = [0.0; 8];
                    for d in &mut self.drives {
                        d.peak = 0.0;
                    }
                }
                // Two marks with nothing between them are one layer.
                if self.out.layers.last().is_some_and(|l| l.mm == 0.0) {
                    self.out.layers.pop();
                }
                self.new_layer(at, self.pos[2]);
            }
            Some(Comment::Feature(f)) => self.feature = f,
            Some(Comment::Pause) => self.pause(at, PauseKind::Pause, None),
            Some(Comment::ColourChange(c)) => self.pause(at, PauseKind::FilamentChange, c),
            Some(Comment::Elapsed(s)) => {
                self.checkpoint(at);
                self.elapsed.push((at, self.raw, s));
            }
            Some(Comment::Total(s)) => self.total = Some(s),
            Some(Comment::Density(v)) => self.density = v,
            Some(Comment::Diameter(v)) => self.diameter = v,
            Some(Comment::FilamentMm(v)) => self.out.slicer_mm = v,
            None => {}
        }
    }

    fn m(&mut self, line: &[u8], at: u64) {
        match code(&line[1..]) {
            Some(82) => self.absolute_e = true,
            Some(83) => self.absolute_e = false,
            Some(0 | 1 | 25 | 226 | 601) => self.pause(at, PauseKind::Pause, None),
            Some(600) => self.pause(at, PauseKind::FilamentChange, None),
            // Bambu: wait for the user.
            Some(400) if Words::read(line).u == Some(1.0) => {
                self.pause(at, PauseKind::Pause, None);
            }
            Some(73) => {
                let w = Words::read(line);
                if let Some(p) = w.p {
                    if self.percents.last().is_none_or(|l| p > l.2) {
                        self.checkpoint(at);
                        self.percents.push((at, self.raw, p));
                    }
                }
                self.remaining = self.remaining.or(w.r);
            }
            _ => {}
        }
    }

    fn g(&mut self, line: &[u8], at: u64) {
        match code(&line[1..]) {
            Some(n @ 0..=3) => self.motion(n, &Words::read(line), at),
            Some(4) => {
                let w = Words::read(line);
                self.raw += w.s.unwrap_or(0.0) + w.p.unwrap_or(0.0) / 1000.0;
            }
            Some(20) => self.unit = 25.4,
            Some(21) => self.unit = 1.0,
            Some(28) => {
                let w = Words::read(line);
                let all = w.xyz.iter().all(Option::is_none);
                for (p, v) in self.pos.iter_mut().zip(w.xyz) {
                    if all || v.is_some() {
                        *p = 0.0;
                    }
                }
            }
            Some(90) => (self.absolute, self.absolute_e) = (true, true),
            Some(91) => (self.absolute, self.absolute_e) = (false, false),
            Some(92) => {
                let w = Words::read(line);
                if w.e.is_none() && w.xyz.iter().all(Option::is_none) {
                    (self.pos, self.e) = ([0.0; 3], 0.0);
                }
                for (p, v) in self.pos.iter_mut().zip(w.xyz) {
                    if let Some(v) = v {
                        *p = v * self.unit;
                    }
                }
                if let Some(v) = w.e {
                    self.e = v * self.unit;
                }
            }
            _ => {}
        }
    }

    fn motion(&mut self, n: u32, w: &Words, at: u64) {
        let u = self.unit;
        let from = self.pos;
        for (p, v) in self.pos.iter_mut().zip(w.xyz) {
            if let Some(v) = v {
                *p = if self.absolute { v * u } else { *p + v * u };
            }
        }
        if let Some(f) = w.f.filter(|f| *f > 0.0) {
            self.speed = f * u / 60.0;
        }
        let de = match w.e {
            Some(v) if self.absolute_e => v * u - self.e,
            Some(v) => v * u,
            None => 0.0,
        };
        self.e += de;

        let to = self.pos;
        let flat = if n >= 2 {
            arc_length(n == 2, from, to, w, u)
        } else {
            (to[0] - from[0]).hypot(to[1] - from[1])
        };
        let length = flat.hypot(to[2] - from[2]);
        let seconds = if length > 1e-9 { length } else { de.abs() } / self.speed;
        self.raw += seconds;

        let new = self.extrude(de, at);
        if de > 0.0 && flat > 1e-6 {
            self.out.print_distance += length;
            if !self.layer_comments {
                let last = self.out.layers.last().map(|l| l.z);
                if last.is_none_or(|z| to[2] > z + LAYER_EPS) {
                    self.new_layer(at, to[2]);
                }
            }
            if let Some(l) = self.out.layers.last_mut() {
                if l.mm == 0.0 {
                    l.z = to[2];
                }
            }
            // Purges and wipe tower ramming run far over what printing asks for.
            let printing = !self.out.layers.is_empty() && self.feature != Feature::WipeTower;
            if length > 1.0 && printing {
                let drive = &mut self.drives[self.tool];
                drive.peak = drive.peak.max(de / seconds);
            }
        } else {
            self.out.travel_distance += length;
        }
        if new > 0.0 {
            if let Some(l) = self.out.layers.last_mut() {
                self.feature_mm[self.feature as usize] += new;
                l.mm += new;
                if l.tool_mm.len() <= self.tool {
                    l.tool_mm.resize(self.tool + 1, 0.0);
                }
                l.tool_mm[self.tool] += new;
            }
        }
    }

    /// Moves the current tool's extruder; returns the new filament pushed out.
    fn extrude(&mut self, de: f64, at: u64) -> f64 {
        if de == 0.0 {
            return 0.0;
        }
        self.reach(self.tool);
        let d = &mut self.drives[self.tool];
        let t = &mut self.out.tools[self.tool];
        d.now += de;
        if de < 0.0 {
            // A wipe retracts over several moves: that is one retraction.
            if !d.retracted {
                t.retractions += 1;
                d.retracted = true;
            }
            return 0.0;
        }
        d.retracted = false;
        let new = d.now - d.furthest;
        // Under a nanometre is rounding.
        if new <= 1e-6 {
            return 0.0;
        }
        d.furthest = d.now;
        t.mm += new;
        t.first_use = t.first_use.or(Some(at));
        t.last_use = Some(at);
        new
    }

    fn reach(&mut self, tool: usize) {
        if self.drives.len() <= tool {
            self.drives.resize(tool + 1, Drive::default());
            self.out.tools.resize(tool + 1, ToolUse::default());
        }
    }

    fn select(&mut self, n: u32, at: u64) {
        if n >= MAX_TOOLS || n as usize == self.tool {
            return;
        }
        let from = self.tool;
        self.tool = n as usize;
        self.reach(self.tool);
        // Picking the first tool isn't a change: nothing was printed with T0 before.
        if self.out.tools.iter().all(|t| t.mm == 0.0) {
            return;
        }
        self.out.tools[self.tool].pickups += 1;
        if let Some(l) = self.out.layers.last_mut() {
            l.toolchanges += 1;
        }
        self.checkpoint(at);
        self.out.toolchanges.push(Toolchange {
            at,
            from,
            to: self.tool,
            layer: self.out.layers.len().checked_sub(1),
            seconds: self.raw,
        });
    }

    fn pause(&mut self, at: u64, kind: PauseKind, colour: Option<String>) {
        if let Some(p) = self.out.pauses.last_mut() {
            // No new plastic since the last one: the slicer's comment and its command.
            if at - p.at <= SAME_PAUSE && p.seconds == self.raw {
                if kind == PauseKind::FilamentChange {
                    p.kind = kind;
                }
                p.colour = p.colour.take().or(colour);
                return;
            }
        }
        self.checkpoint(at);
        self.out.pauses.push(Pause {
            at,
            kind,
            layer: self.out.layers.len().checked_sub(1),
            seconds: self.raw,
            tool: self.tool,
            colour,
        });
    }

    fn new_layer(&mut self, at: u64, z: f64) {
        self.checkpoint(at);
        // Its start in raw seconds; `finish` makes it the layer's length.
        self.out.layers.push(Layer {
            start: at,
            z,
            seconds: self.raw,
            ..Layer::default()
        });
    }

    fn checkpoint(&mut self, at: u64) {
        self.next_checkpoint = at + self.step;
        if self.out.checkpoints.last().is_some_and(|c| c.at == at) {
            return;
        }
        self.out.checkpoints.push(Checkpoint {
            at,
            seconds: self.raw,
            tool_mm: self.out.tools.iter().map(|t| t.mm).collect(),
        });
    }

    fn finish(mut self) -> Stats {
        if self.out.layers.last().is_some_and(|l| l.mm == 0.0) {
            self.out.layers.pop();
        }
        self.checkpoint(self.out.bytes);
        let (anchors, source) = self.anchors();
        let mut out = self.out;
        out.time_source = source;
        out.seconds = anchors.last().map_or(0.0, |a| a.seconds);

        let time = |at: u64, raw: f64| real_seconds(&anchors, at, raw);
        for c in &mut out.checkpoints {
            c.seconds = time(c.at, c.seconds);
        }
        for p in &mut out.pauses {
            p.seconds = time(p.at, p.seconds);
        }
        for t in &mut out.toolchanges {
            t.seconds = time(t.at, t.seconds);
        }
        let mut end = out.seconds;
        for l in out.layers.iter_mut().rev() {
            let start = time(l.start, l.seconds);
            l.seconds = end - start;
            end = start;
        }

        let mut held = 0.0;
        for c in &out.toolchanges {
            out.tools[c.from].seconds += c.seconds - held;
            held = c.seconds;
        }
        let last = out.toolchanges.last().map_or(self.tool, |c| c.to);
        if let Some(t) = out.tools.get_mut(last) {
            t.seconds += out.seconds - held;
        }

        out.mm = out.tools.iter().map(|t| t.mm).sum();
        out.start_mm = (out.mm - out.layers.iter().map(|l| l.mm).sum::<f64>()).max(0.0);
        for (i, (t, d)) in out.tools.iter_mut().zip(&self.drives).enumerate() {
            let r = nth(&self.diameter, i).unwrap_or(DEFAULT_DIAMETER) / 2.0;
            let area = PI * r * r;
            t.peak_flow = d.peak * area;
            // mm³ × g/cm³ / 1000.
            t.grams = nth(&self.density, i).map(|g| t.mm * area * g / 1000.0);
        }
        out.grams = out
            .tools
            .iter()
            .filter(|t| t.mm > 0.0)
            .map(|t| t.grams)
            .sum();
        const FEATURES: [Feature; 8] = [
            Feature::Other,
            Feature::Wall,
            Feature::Infill,
            Feature::Surface,
            Feature::Bridge,
            Feature::Support,
            Feature::SkirtBrim,
            Feature::WipeTower,
        ];
        out.features = FEATURES
            .into_iter()
            .map(|feature| FeatureUse {
                feature,
                mm: self.feature_mm[feature as usize],
            })
            .filter(|f| f.mm > 0.0)
            .collect();
        out
    }

    /// The points real time is known at, start and end included.
    fn anchors(&self) -> (Vec<Anchor>, TimeSource) {
        let total = self
            .total
            .or(self.elapsed.last().map(|e| e.2))
            .or(self.remaining.map(|m| m * 60.0))
            .filter(|t| *t > 0.0);
        let mut anchors = vec![Anchor {
            at: 0,
            raw: 0.0,
            seconds: 0.0,
        }];
        let mut marks = 0;
        if let Some(total) = total {
            let percents = self
                .percents
                .iter()
                .map(|&(at, raw, p)| (at, raw, total * p / 100.0));
            let known: Vec<_> = if self.elapsed.is_empty() {
                percents.collect()
            } else {
                self.elapsed.clone()
            };
            for (at, raw, seconds) in known {
                let last = anchors.last().map_or(0.0, |a| a.seconds);
                if seconds > last && seconds < total {
                    anchors.push(Anchor { at, raw, seconds });
                    marks += 1;
                }
            }
        }
        anchors.push(Anchor {
            at: self.out.bytes,
            raw: self.raw,
            seconds: total.unwrap_or(self.raw),
        });
        let source = match (total, marks) {
            (None, _) => TimeSource::MoveSpeeds,
            (_, 0) => TimeSource::SlicerTotal,
            _ => TimeSource::SlicerMarks,
        };
        (anchors, source)
    }
}

/// Between two anchors time runs with the moves; with none between them, by the byte.
fn real_seconds(anchors: &[Anchor], at: u64, raw: f64) -> f64 {
    let i = anchors
        .partition_point(|a| a.at <= at)
        .clamp(1, anchors.len() - 1);
    let (a, b) = (&anchors[i - 1], &anchors[i]);
    let f = if b.raw - a.raw > 1e-9 {
        (raw - a.raw) / (b.raw - a.raw)
    } else if b.at > a.at {
        (at - a.at) as f64 / (b.at - a.at) as f64
    } else {
        1.0
    };
    a.seconds + (b.seconds - a.seconds) * f.clamp(0.0, 1.0)
}

/// Item `i`, or the only one.
fn nth(v: &[f64], i: usize) -> Option<f64> {
    v.get(i)
        .or(if v.len() == 1 { v.first() } else { None })
        .copied()
        .filter(|v| *v > 0.0)
}

fn arc_length(cw: bool, p: [f64; 3], q: [f64; 3], w: &Words, u: f64) -> f64 {
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let chord = dx.hypot(dy);
    if w.i.is_none() && w.j.is_none() {
        // R form: the short way round, the long way when R is negative.
        let Some(r) = w.r.map(|r| r * u) else {
            return chord;
        };
        let angle = 2.0 * (chord / (2.0 * r.abs())).min(1.0).asin();
        return r.abs() * if r < 0.0 { TAU - angle } else { angle };
    }
    let (i, j) = (w.i.unwrap_or(0.0) * u, w.j.unwrap_or(0.0) * u);
    let r = i.hypot(j);
    if r < 1e-9 {
        return chord;
    }
    if chord < 1e-6 {
        return TAU * r;
    }
    let start = (-j).atan2(-i);
    let end = (dy - j).atan2(dx - i);
    let sweep = if cw { start - end } else { end - start };
    r * sweep.rem_euclid(TAU)
}

#[derive(Default)]
struct Words {
    xyz: [Option<f64>; 3],
    e: Option<f64>,
    f: Option<f64>,
    i: Option<f64>,
    j: Option<f64>,
    p: Option<f64>,
    r: Option<f64>,
    s: Option<f64>,
    u: Option<f64>,
}

impl Words {
    /// The words after the command itself.
    fn read(line: &[u8]) -> Words {
        let mut w = Words::default();
        let mut i = 1;
        while line
            .get(i)
            .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
        {
            i += 1;
        }
        while let Some(&b) = line.get(i) {
            if b == b';' {
                break;
            }
            i += 1;
            let slot = match b.to_ascii_uppercase() {
                b'X' => &mut w.xyz[0],
                b'Y' => &mut w.xyz[1],
                b'Z' => &mut w.xyz[2],
                b'E' => &mut w.e,
                b'F' => &mut w.f,
                b'I' => &mut w.i,
                b'J' => &mut w.j,
                b'P' => &mut w.p,
                b'R' => &mut w.r,
                b'S' => &mut w.s,
                b'U' => &mut w.u,
                _ => continue,
            };
            // A bare axis letter (`G28 X`) still names the axis.
            let (v, n) = number::read(&line[i..]).unwrap_or((0.0, 0));
            *slot = Some(v);
            i += n;
        }
        w
    }
}

/// The number of a command (`1` of `G1`). None for `G29.1`, `M73.2` and such.
fn code(s: &[u8]) -> Option<u32> {
    let n = s.iter().take_while(|b| b.is_ascii_digit()).count();
    if n == 0 || s.get(n) == Some(&b'.') {
        return None;
    }
    digits(&s[..n])
}

/// A whole number and nothing after it but space or a comment.
fn whole(s: &[u8]) -> Option<u32> {
    let n = s.iter().take_while(|b| b.is_ascii_digit()).count();
    match s.get(n) {
        None | Some(b';') => digits(&s[..n]),
        Some(b) if b.is_ascii_whitespace() => digits(&s[..n]),
        _ => None,
    }
}

fn digits(s: &[u8]) -> Option<u32> {
    std::str::from_utf8(s).ok()?.parse().ok()
}

/// What follows `key`, upper or lower case.
fn value<'a>(word: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    let (head, rest) = word.split_at_checked(key.len())?;
    head.eq_ignore_ascii_case(key).then_some(rest)
}
