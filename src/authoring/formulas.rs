//! Applying a garment's formulas (`crate::garment::formulas`) to its rest geometry.
//!
//! Every rule is evaluated, then applied in the order the rules are listed: a point is moved
//! to its coordinate, a boundary scaled to its length, a dart resized about its middle, each
//! as the edit a person would make (the neighbouring curves follow, the piece is re-originated,
//! seams and grading keep their boundary names). The rules are applied again until none moves
//! anything; rules that undo each other never get there and are refused.
use super::*;
use crate::garment::formulas::{FormulaTarget, Moving, Rule};

/// A rule holds when it is this close, metres.
const TOLERANCE_M: f64 = 1e-9;
/// How often the rules are applied before they are taken to contradict each other.
const ROUNDS: usize = 8;

fn contour_point(polygon: &PolygonPattern, name: &str) -> Result<usize, String> {
    polygon
        .edges
        .iter()
        .position(|e| e == name)
        .ok_or_else(|| format!("no outline point starts a boundary named '{name}'"))
}

/// The diamond dart whose first boundary is `name`: its index among the piece's holes.
fn dart(polygon: &PolygonPattern, name: &str) -> Result<usize, String> {
    let index = polygon
        .holes
        .iter()
        .position(|h| h.edges.first().is_some_and(|e| e == name))
        .ok_or_else(|| format!("no dart's first boundary is named '{name}'"))?;
    if polygon.holes[index].points.len() != 4 {
        return Err(format!("'{name}' is not a diamond dart"));
    }
    Ok(index)
}

/// Make `rule` hold, its formula being worth `value` metres. Returns how far it was off.
fn apply_rule(template: &mut GarmentTemplate, rule: &Rule, value: f64) -> Result<f64, String> {
    let index = panel_index(template, &rule.panel)?;
    let p = &mut template.panels[index];
    let polygon = p
        .polygon
        .as_ref()
        .ok_or("This panel has no editable contour")?;
    match &rule.target {
        FormulaTarget::PointX { point, from } | FormulaTarget::PointY { point, from } => {
            let (k, j) = (
                contour_point(polygon, point)?,
                contour_point(polygon, from)?,
            );
            if k == j {
                return Err("a point cannot be measured from itself".into());
            }
            let axis = if matches!(rule.target, FormulaTarget::PointX { .. }) {
                DVec2::X
            } else {
                DVec2::Y
            };
            let off = value - (polygon.points[k] - polygon.points[j]).dot(axis);
            if off.abs() > TOLERANCE_M {
                remap_anchors(p, &[k], |q| q + axis * off)?;
                normalize(p);
            }
            Ok(off.abs())
        }
        FormulaTarget::EdgeLength { edge, moving } => {
            let off = value - edge_length(polygon, edge)?;
            if off.abs() > TOLERANCE_M {
                let moving = match moving {
                    Moving::Start => arrange2d::SegmentEnd::Start,
                    Moving::Center => arrange2d::SegmentEnd::Center,
                    Moving::End => arrange2d::SegmentEnd::End,
                };
                set_length(p, edge, value, moving)?;
            }
            Ok(off.abs())
        }
        FormulaTarget::DartWidth { dart: name } | FormulaTarget::DartHeight { dart: name } => {
            let h = dart(polygon, name)?;
            let points = &polygon.holes[h].points;
            let lo = points.iter().copied().fold(DVec2::INFINITY, DVec2::min);
            let hi = points.iter().copied().fold(DVec2::NEG_INFINITY, DVec2::max);
            let (center, mut size) = ((lo + hi) / 2., hi - lo);
            let axis = if matches!(rule.target, FormulaTarget::DartWidth { .. }) {
                0
            } else {
                1
            };
            let off = value - size[axis];
            if off.abs() <= TOLERANCE_M {
                return Ok(0.);
            }
            let before = size[axis];
            size[axis] = value;
            // What a diamond dart may be when it is made (`topology::diamond_dart`).
            if !(0.002..=0.2).contains(&size.x)
                || !(0.01..=1.0).contains(&size.y)
                || size.y < 2. * size.x - TOLERANCE_M
            {
                return Err(
                    "a diamond dart needs a 2–200 mm intake and a height of at least twice it, up to 1 m"
                        .into(),
                );
            }
            let factor = value / before;
            for q in &mut p.polygon.as_mut().unwrap().holes[h].points {
                q[axis] = center[axis] + (q[axis] - center[axis]) * factor;
            }
            Ok(off.abs())
        }
    }
}

/// Bring the template's geometry to what its formulas say. A template without formulas, or
/// whose formulas already hold, is left as it is; empty formulas are dropped.
pub(super) fn settle(template: &mut GarmentTemplate) -> Result<(), String> {
    let Some(formulas) = template.formulas.clone() else {
        return Ok(());
    };
    if formulas.is_empty() {
        template.formulas = None;
        return Ok(());
    }
    formulas.validate()?;
    let values: Vec<f64> = formulas
        .rules
        .iter()
        .map(|rule| formulas.rule_metres(rule))
        .collect::<Result<_, _>>()?;
    let before = template.panels.clone();
    for _ in 0..ROUNDS {
        let mut off = 0f64;
        for (rule, value) in formulas.rules.iter().zip(&values) {
            let moved = apply_rule(template, rule, *value)
                .map_err(|e| format!("{} on {}: {e}", rule.target.describe(), rule.panel))?;
            off = off.max(moved);
        }
        if off <= TOLERANCE_M {
            ease_changed_seams(template, &before);
            return Ok(());
        }
    }
    Err("The formulas cannot all hold at once: one undoes what another sets".into())
}

/// A formula that moved a sewn boundary leaves its seam with sides of unequal length until
/// the piece across the seam follows. As the other edits that resize a piece do, the seams of
/// the pieces that changed are marked as eased, so the pattern still compiles; the difference
/// shows in the sewing audit.
fn ease_changed_seams(template: &mut GarmentTemplate, before: &[crate::garment::template::Panel]) {
    let changed: Vec<String> = template
        .panels
        .iter()
        .filter(|p| {
            before.iter().find(|b| b.id == p.id).is_none_or(|b| {
                serde_json::to_value(&b.polygon).ok() != serde_json::to_value(&p.polygon).ok()
            })
        })
        .map(|p| p.id.clone())
        .collect();
    for seam in &mut template.seams {
        if seam.references().any(|r| changed.contains(&r.panel)) {
            seam.allow_ease = true;
        }
    }
}

/// How far each rule is from holding on `template`, metres, in the rules' order; an error for
/// a rule whose formula or target cannot be read. Nothing is changed.
pub fn residuals(template: &GarmentTemplate) -> Vec<Result<f64, String>> {
    let Some(formulas) = &template.formulas else {
        return vec![];
    };
    formulas
        .rules
        .iter()
        .map(|rule| {
            let value = formulas.rule_metres(rule)?;
            let mut copy = template.clone();
            apply_rule(&mut copy, rule, value)
                .map_err(|e| format!("{} on {}: {e}", rule.target.describe(), rule.panel))
        })
        .collect()
}
