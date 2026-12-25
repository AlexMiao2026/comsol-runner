//! Labels share one ordered set of occupied intervals on both desktops.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct LabelBox {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Zero widths reserve space without requesting a label. A native track may grow downward.
#[cfg_attr(feature = "swift", uniffi::export)]
pub fn place_labels(
    boxes: Vec<LabelBox>,
    widths: Vec<f64>,
    left: f64,
    right: f64,
    height: Option<f64>,
) -> Vec<Option<LabelBox>> {
    let mut used = boxes.clone();
    used.sort_by(|a, b| a.x.total_cmp(&b.x));
    boxes
        .into_iter()
        .zip(widths)
        .map(|(item, width)| {
            if width <= 0. || right <= left {
                return None;
            }
            let w = width.min(right - left);
            let h = if height.is_some() { 13. } else { 14. };
            let ideal = item.x + (item.w - w) / 2.;
            let mut y = (item.y + (item.h - h) / 2.).max(0.);
            if let Some(limit) = height {
                if w < width || limit < h {
                    return None;
                }
                y = y.min(limit - h);
            }
            loop {
                let mut next = f64::INFINITY;
                let mut best: Option<f64> = None;
                let mut start = left;
                for other in used.iter().filter(|r| r.y + r.h + 1. > y && r.y < y + h + 1.).map(Some).chain([None]) {
                    let limit = other.map_or(right, |r| r.x - 2.);
                    if limit - start >= w {
                        let candidate = ideal.max(start).min(limit - w);
                        if best.is_none_or(|x| (x - ideal).abs() > (candidate - ideal).abs()) {
                            best = Some(candidate);
                        }
                    }
                    if let Some(r) = other {
                        start = start.max(r.x + r.w + 2.);
                        next = next.min(r.y + r.h + 1.);
                    }
                }
                if let Some(x) = best {
                    let label = LabelBox { x, y, w, h };
                    used.insert(used.partition_point(|r| r.x <= x), label);
                    return Some(label);
                }
                if height.is_some() || !next.is_finite() || next <= y {
                    return None;
                }
                y = next;
            }
        })
        .collect()
}

#[test]
fn labels_avoid_clips_and_each_other_and_only_grow_on_request() {
    let clip = LabelBox { x: 48., y: 0., w: 4., h: 14. };
    let labels = place_labels(vec![clip, clip, clip], vec![42.; 3], 0., 100., Some(14.));
    assert!(labels[0].unwrap().x + 42. < clip.x);
    assert!(labels[1].unwrap().x > 52.);
    assert!(labels[2].is_none());
    assert_eq!(place_labels(vec![clip], vec![80.], 0., 100., None)[0].unwrap().y, 15.);
}
