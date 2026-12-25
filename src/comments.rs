//! The slicer comments that matter.

use crate::Feature;

pub enum Comment {
    Layer,
    Feature(Feature),
    Pause,
    ColourChange(Option<String>),
    /// Seconds since the start (Cura, after each layer).
    Elapsed(f64),
    /// The slicer's estimate for the whole print, seconds.
    Total(f64),
    Density(Vec<f64>),
    Diameter(Vec<f64>),
    FilamentMm(Vec<f64>),
}

/// Reads the text after `;`.
pub fn read(c: &[u8]) -> Option<Comment> {
    let text = std::str::from_utf8(c).ok()?.trim();
    let tag = |keys: &[&str]| keys.iter().find_map(|k| text.strip_prefix(k));
    match *text.as_bytes().first()? {
        b'L' | b'C' if text == "LAYER_CHANGE" || text == "CHANGE_LAYER" => Some(Comment::Layer),
        b'L' => {
            let n = tag(&["LAYER:"])?;
            n.trim().parse::<i64>().ok().map(|_| Comment::Layer)
        }
        b'C' => {
            let rest = tag(&["COLOR_CHANGE"])?;
            let colour = rest.split(',').map(str::trim).find(|p| p.starts_with('#'));
            Some(Comment::ColourChange(colour.map(str::to_ascii_lowercase)))
        }
        b'P' if matches!(text, "PAUSE_PRINT" | "PAUSE_PRINTING") => Some(Comment::Pause),
        b'T' => {
            if let Some(f) = tag(&["TYPE:"]) {
                Some(Comment::Feature(feature(f)))
            } else if let Some(s) = tag(&["TIME_ELAPSED:"]) {
                s.trim().parse().ok().map(Comment::Elapsed)
            } else {
                tag(&["TIME:"])?.trim().parse().ok().map(Comment::Total)
            }
        }
        b'F' => tag(&["FEATURE:"]).map(|f| Comment::Feature(feature(f))),
        b'm' => {
            // Bambu and Orca: `model printing time: …; total estimated time: 19m 36s`.
            let (_, t) = tag(&["model printing time:"])?.split_once("total estimated time:")?;
            duration(t).map(Comment::Total)
        }
        b'e' => {
            // Only the normal mode: `(silent mode)` is another estimate.
            let t = tag(&[
                "estimated printing time (normal mode)",
                "estimated printing time",
            ])?;
            duration(t.trim_start().strip_prefix('=')?).map(Comment::Total)
        }
        b'f' => {
            if let Some(v) = tag(&["filament_density"]) {
                numbers(v).map(Comment::Density)
            } else if let Some(v) = tag(&["filament_diameter"]) {
                numbers(v).map(Comment::Diameter)
            } else {
                numbers(tag(&["filament used [mm]"])?).map(Comment::FilamentMm)
            }
        }
        _ => None,
    }
}

/// `= 1.24,1.27` or `: 1.24`.
fn numbers(s: &str) -> Option<Vec<f64>> {
    let s = s.trim_start().strip_prefix(['=', ':'])?;
    s.split([',', ';']).map(|n| n.trim().parse().ok()).collect()
}

/// `1d 2h 3m 4s`, any part left out.
pub fn duration(s: &str) -> Option<f64> {
    let mut total = 0.0;
    let mut any = false;
    for part in s.split_whitespace() {
        let unit = match part.chars().last()? {
            'd' => 86400.0,
            'h' => 3600.0,
            'm' => 60.0,
            's' => 1.0,
            _ => return None,
        };
        total += part[..part.len() - 1].parse::<f64>().ok()? * unit;
        any = true;
    }
    any.then_some(total)
}

fn feature(name: &str) -> Feature {
    let n = name.trim().to_ascii_lowercase();
    let has = |parts: &[&str]| parts.iter().any(|p| n.contains(p));
    // The order matters: "support interface" isn't a surface, "solid infill" is.
    if has(&["tower"]) {
        Feature::WipeTower
    } else if has(&["support"]) {
        Feature::Support
    } else if has(&["skirt", "brim"]) {
        Feature::SkirtBrim
    } else if has(&["bridge"]) {
        Feature::Bridge
    } else if has(&["wall", "perimeter"]) {
        Feature::Wall
    } else if has(&["surface", "solid infill", "skin", "ironing"]) {
        Feature::Surface
    } else if has(&["infill", "fill"]) {
        Feature::Infill
    } else {
        Feature::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(duration(" 19m 36s"), Some(1176.0));
        assert_eq!(duration("1d 2h 0m 4s"), Some(93604.0));
        assert_eq!(duration("0.412410s"), Some(0.41241));
        assert_eq!(duration("soon"), None);
        assert_eq!(duration(""), None);
    }

    #[test]
    fn features() {
        assert_eq!(feature("Prime tower"), Feature::WipeTower);
        assert_eq!(feature("Support interface"), Feature::Support);
        assert_eq!(feature("Internal solid infill"), Feature::Surface);
        assert_eq!(feature("Sparse infill"), Feature::Infill);
        assert_eq!(feature("WALL-OUTER"), Feature::Wall);
        assert_eq!(feature("Overhang wall"), Feature::Wall);
    }
}
