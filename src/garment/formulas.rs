//! Formulas on a pattern: named measurements, variables defined over them, and rules that set
//! a point's coordinate, a boundary's length or a dart's size from a formula.
//!
//! This is the model only: what is stored, and what each formula is worth. Nothing here moves
//! a point; `crate::authoring` applies the rules to the rest geometry, as one edit. Formulas are
//! in millimetres, as pattern drafting writes them (`waist/4 + 10`); the pattern itself stays in
//! metres.
//!
//! A rule names what it sets by the pattern's stable identifiers, never by an index: a contour
//! point by the boundary that starts at it, a boundary by its own name, a dart by the name of
//! its first boundary.
use super::formula;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The largest value a formula may give, millimetres: 50 m, the longest boundary an edit takes.
pub const MAX_MM: f64 = 50_000.;

/// Measurements, variables and rules of a garment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Formulas {
    /// Named measurements, millimetres.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub measurements: BTreeMap<String, f64>,
    /// Named variables: each a formula over the measurements and the other variables.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variables: BTreeMap<String, String>,
    /// What the formulas set, in the order they are applied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
}

/// One thing a formula sets on a piece.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// The piece's id.
    pub panel: String,
    pub target: FormulaTarget,
    /// The formula, in millimetres.
    pub formula: String,
}

/// The end of a boundary that moves when its length is set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moving {
    Start,
    Center,
    #[default]
    End,
}

/// What a rule sets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FormulaTarget {
    /// How far the contour point at the start of boundary `point` lies from the one at the
    /// start of boundary `from`, along the piece's material X axis (to the right on the board).
    PointX { point: String, from: String },
    /// The same along the material Y axis (downwards on the board).
    PointY { point: String, from: String },
    /// The length of a boundary, along its curve. `moving` is the end that moves.
    EdgeLength {
        edge: String,
        #[serde(default)]
        moving: Moving,
    },
    /// The intake of a diamond dart (its extent along material X), named by its first
    /// boundary (`diamond_1_1`).
    DartWidth { dart: String },
    /// The height of a diamond dart (its extent along material Y).
    DartHeight { dart: String },
}

impl FormulaTarget {
    /// A short description for messages and lists.
    pub fn describe(&self) -> String {
        match self {
            Self::PointX { point, from } => format!("X of point {point} from {from}"),
            Self::PointY { point, from } => format!("Y of point {point} from {from}"),
            Self::EdgeLength { edge, .. } => format!("length of {edge}"),
            Self::DartWidth { dart } => format!("intake of dart {dart}"),
            Self::DartHeight { dart } => format!("height of dart {dart}"),
        }
    }

    /// Whether two targets set the same quantity (whatever end moves).
    pub fn same_quantity(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::EdgeLength { edge: a, .. }, Self::EdgeLength { edge: b, .. }) => a == b,
            (a, b) => a == b,
        }
    }
}

/// Whether `name` can name a measurement or a variable: as the formulas read names, and not
/// one of the marks other drafting programs put in front (`#`, `@`).
pub fn name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
        && name.chars().count() <= 40
        && formula::names(name).is_ok_and(|names| names == [name.to_string()])
}

impl Formulas {
    pub fn is_empty(&self) -> bool {
        self.measurements.is_empty() && self.variables.is_empty() && self.rules.is_empty()
    }

    fn resolve(&self, name: &str, stack: &mut Vec<String>) -> Result<f64, String> {
        if let Some(value) = self.measurements.get(name) {
            return Ok(*value);
        }
        let Some(source) = self.variables.get(name) else {
            return Err(format!("'{name}' is not a measurement or a variable"));
        };
        if stack.iter().any(|n| n == name) {
            return Err(format!(
                "'{name}' is defined by itself ({} → {name})",
                stack.join(" → ")
            ));
        }
        stack.push(name.to_string());
        let value = formula::evaluate(source, &mut |n| self.resolve(n, stack));
        stack.pop();
        value.map_err(|e| {
            // An error from deeper down already names its variable.
            if e.starts_with('\'') {
                e
            } else {
                format!("'{name}': {e}")
            }
        })
    }

    /// What a measurement or a variable is worth, millimetres.
    pub fn value(&self, name: &str) -> Result<f64, String> {
        self.resolve(name, &mut vec![])
    }

    /// What a formula is worth, millimetres.
    pub fn evaluate(&self, source: &str) -> Result<f64, String> {
        formula::evaluate(source, &mut |n| self.resolve(n, &mut vec![]))
    }

    /// What a rule's formula is worth, metres, within what a pattern can hold.
    pub fn rule_metres(&self, rule: &Rule) -> Result<f64, String> {
        let mm = self
            .evaluate(&rule.formula)
            .map_err(|e| format!("{} on {}: {e}", rule.target.describe(), rule.panel))?;
        if mm.abs() > MAX_MM {
            return Err(format!(
                "{} on {}: {mm} mm is beyond {MAX_MM} mm",
                rule.target.describe(),
                rule.panel
            ));
        }
        Ok(mm / 1000.)
    }

    /// Every variable's value, millimetres.
    pub fn variable_values(&self) -> Result<BTreeMap<String, f64>, String> {
        self.variables
            .keys()
            .map(|name| Ok((name.clone(), self.value(name)?)))
            .collect()
    }

    /// The measurements and variables a formula reads, directly or through variables.
    pub fn reads(&self, source: &str) -> Result<Vec<String>, String> {
        let mut out: Vec<String> = vec![];
        let mut open = formula::names(source)?;
        while let Some(name) = open.pop() {
            if out.contains(&name) {
                continue;
            }
            if let Some(inner) = self.variables.get(&name) {
                open.extend(formula::names(inner)?);
            }
            out.push(name);
        }
        out.sort();
        Ok(out)
    }

    /// Check names, values and formulas, and that no quantity is set twice. Whether the rules'
    /// targets exist is the pattern's to say (`crate::authoring`).
    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in &self.measurements {
            if !name_ok(name) {
                return Err(format!(
                    "'{name}' cannot name a measurement: use letters, digits and _, starting with a letter"
                ));
            }
            if !value.is_finite() || value.abs() > MAX_MM {
                return Err(format!("Measurement '{name}' must be within ±{MAX_MM} mm"));
            }
        }
        for name in self.variables.keys() {
            if !name_ok(name) {
                return Err(format!(
                    "'{name}' cannot name a variable: use letters, digits and _, starting with a letter"
                ));
            }
            if self.measurements.contains_key(name) {
                return Err(format!("'{name}' is both a measurement and a variable"));
            }
            self.value(name)?;
        }
        for (k, rule) in self.rules.iter().enumerate() {
            self.rule_metres(rule)?;
            if self.rules[..k]
                .iter()
                .any(|r| r.panel == rule.panel && r.target.same_quantity(&rule.target))
            {
                return Err(format!(
                    "Two formulas set the {} on {}",
                    rule.target.describe(),
                    rule.panel
                ));
            }
        }
        Ok(())
    }
}
