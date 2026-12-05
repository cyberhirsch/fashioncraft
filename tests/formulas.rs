//! Formulas on pattern points, boundary lengths and darts: evaluated from named measurements,
//! re-evaluated as one undoable edit when a measurement changes, saved with the template and
//! read back, without touching older files or grading.
use fashioncraft::{
    authoring::{self, Command, History},
    garment::{
        GarmentTemplate,
        formulas::{FormulaTarget, Formulas, Moving, Rule},
        grading,
    },
};
use glam::DVec2;
use serde_json::Value;
use std::path::PathBuf;

fn example(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples/templates")
        .join(name)
}

fn shirt() -> GarmentTemplate {
    GarmentTemplate::load(&example("tshirt.json")).unwrap()
}

fn run(template: &GarmentTemplate, command: Command) -> GarmentTemplate {
    authoring::apply(template, command).unwrap().template
}

fn point(template: &GarmentTemplate, panel: &str, name: &str) -> DVec2 {
    let polygon = template
        .panels
        .iter()
        .find(|p| p.id == panel)
        .unwrap()
        .polygon
        .as_ref()
        .unwrap();
    polygon.points[polygon.edges.iter().position(|e| e == name).unwrap()]
}

fn length(template: &GarmentTemplate, panel: &str, edge: &str) -> f64 {
    let polygon = template
        .panels
        .iter()
        .find(|p| p.id == panel)
        .unwrap()
        .polygon
        .as_ref()
        .unwrap();
    polygon
        .paths()
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == edge)
        .unwrap()
        .1
        .windows(2)
        .map(|w| w[0].distance(w[1]))
        .sum()
}

fn measurement(name: &str, mm: f64) -> Command {
    Command::SetMeasurement {
        name: name.into(),
        value_mm: Some(mm),
    }
}

fn formula(panel: &str, target: FormulaTarget, source: &str) -> Command {
    Command::SetFormula {
        panel: panel.into(),
        target,
        formula: Some(source.into()),
    }
}

fn hem_width() -> FormulaTarget {
    // The hem runs from the point where it starts to the point where `side-left` starts.
    FormulaTarget::PointX {
        point: "hem".into(),
        from: "side-left".into(),
    }
}

/// A shirt whose front hem, side seam and a dart follow `chest`, `ease` and `drop`.
fn drafted() -> GarmentTemplate {
    let mut t = shirt();
    for (name, mm) in [("chest", 960.), ("ease", 40.), ("drop", 420.)] {
        t = run(&t, measurement(name, mm));
    }
    t = run(
        &t,
        Command::SetVariable {
            name: "half".into(),
            formula: Some("(chest + ease) / 2".into()),
        },
    );
    t = run(&t, formula("front", hem_width(), "half"));
    t = run(
        &t,
        formula(
            "front",
            FormulaTarget::EdgeLength {
                edge: "side-right".into(),
                moving: Moving::End,
            },
            "drop",
        ),
    );
    t = run(
        &t,
        Command::DiamondDart {
            panel: "front".into(),
            center: DVec2::new(0.5, 0.45),
            width: 0.02,
            height: 0.12,
        },
    );
    let dart = t.panels[0].polygon.as_ref().unwrap().holes[0].edges[0].clone();
    t = run(
        &t,
        formula(
            "front",
            FormulaTarget::DartWidth { dart: dart.clone() },
            "chest / 40",
        ),
    );
    run(
        &t,
        formula("front", FormulaTarget::DartHeight { dart }, "drop / 3"),
    )
}

fn dart_size(template: &GarmentTemplate) -> DVec2 {
    let hole = &template.panels[0].polygon.as_ref().unwrap().holes[0];
    let lo = hole
        .points
        .iter()
        .copied()
        .fold(DVec2::INFINITY, DVec2::min);
    let hi = hole
        .points
        .iter()
        .copied()
        .fold(DVec2::NEG_INFINITY, DVec2::max);
    hi - lo
}

fn hem(template: &GarmentTemplate) -> f64 {
    (point(template, "front", "hem") - point(template, "front", "side-left")).x
}

#[test]
fn formulas_set_a_point_a_length_and_a_dart_from_named_measurements() {
    let t = drafted();
    let formulas = t.formulas.as_ref().unwrap();
    assert_eq!(formulas.value("half").unwrap(), 500.);
    assert_eq!(formulas.rules.len(), 4);
    assert!((hem(&t) - 0.5).abs() < 1e-9, "{}", hem(&t));
    assert!((length(&t, "front", "side-right") - 0.42).abs() < 1e-9);
    let dart = dart_size(&t);
    assert!(
        (dart.x - 0.024).abs() < 1e-9 && (dart.y - 0.14).abs() < 1e-9,
        "{dart}"
    );
    // Every rule holds, and the pattern still compiles with its seams.
    assert!(
        authoring::formula_residuals(&t)
            .iter()
            .all(|r| *r.as_ref().unwrap() < 1e-9)
    );
    t.compile().unwrap();
    // The back piece, which has no rule, is as it was.
    let before = shirt();
    assert_eq!(
        serde_json::to_value(&before.panels[1].polygon).unwrap(),
        serde_json::to_value(&t.panels[1].polygon).unwrap()
    );
}

#[test]
fn a_measurement_change_re_evaluates_everything_as_one_undoable_edit() {
    let before = drafted();
    let mut history = History::default();
    // One command, one history entry: the hem, the dart's intake and the variable all follow.
    let edit = authoring::apply(&before, measurement("chest", 1040.)).unwrap();
    history.record_named(before.clone(), "Measurement chest");
    let after = edit.template;
    assert_eq!(history.done().count(), 1);
    assert_eq!(
        after.formulas.as_ref().unwrap().value("half").unwrap(),
        540.
    );
    assert!((hem(&after) - 0.54).abs() < 1e-9);
    assert!((dart_size(&after).x - 0.026).abs() < 1e-9);
    // What does not read `chest` stays: the side seam's length and the dart's height.
    assert!((length(&after, "front", "side-right") - 0.42).abs() < 1e-9);
    assert!((dart_size(&after).y - 0.14).abs() < 1e-9);
    // The rest geometry changed, so the simulation starts over.
    assert!(edit.reset_simulation);

    // Undo gives the template before, formulas and geometry; redo the one after.
    let undone = history.restore(&after, false).unwrap().template;
    assert_eq!(
        serde_json::to_value(&undone).unwrap(),
        serde_json::to_value(&before).unwrap()
    );
    assert!((hem(&undone) - 0.5).abs() < 1e-9);
    let redone = history.restore(&undone, true).unwrap().template;
    assert_eq!(
        serde_json::to_value(&redone).unwrap(),
        serde_json::to_value(&after).unwrap()
    );
    assert_eq!(history.done().count(), 1);

    // A measurement no formula reads changes no geometry and does not reset the simulation.
    let spare = authoring::apply(&after, measurement("sleeve", 600.)).unwrap();
    assert!(!spare.reset_simulation);
    assert_eq!(
        serde_json::to_value(&spare.template.panels).unwrap(),
        serde_json::to_value(&after.panels).unwrap()
    );
}

#[test]
fn formulas_are_saved_with_the_template_and_read_back() {
    let t = drafted();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("drafted.json");
    t.save(&path).unwrap();
    let json: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(json["version"], 2, "the format's version is unchanged");
    assert_eq!(json["formulas"]["measurements"]["chest"], 960.);
    assert_eq!(json["formulas"]["variables"]["half"], "(chest + ease) / 2");
    assert_eq!(json["formulas"]["rules"][0]["target"]["kind"], "point_x");
    assert_eq!(json["formulas"]["rules"][0]["target"]["point"], "hem");
    // No rule names a vertex or an index.
    let rules = serde_json::to_string(&json["formulas"]["rules"]).unwrap();
    assert!(
        !rules.contains("index") && !rules.contains("vertex"),
        "{rules}"
    );

    let reopened = GarmentTemplate::load(&path).unwrap();
    assert_eq!(reopened.formulas, t.formulas);
    assert_eq!(
        serde_json::to_value(&reopened).unwrap(),
        serde_json::to_value(&t).unwrap()
    );
    // Reopened, the formulas still drive the pattern, and applying them again moves nothing.
    let again = run(&reopened, Command::ApplyFormulas {});
    assert_eq!(
        serde_json::to_value(&again.panels).unwrap(),
        serde_json::to_value(&reopened.panels).unwrap()
    );
    let changed = run(&reopened, measurement("ease", 60.));
    assert!((hem(&changed) - 0.51).abs() < 1e-9);
}

#[test]
fn files_without_formulas_are_read_and_written_as_before() {
    for name in [
        "tshirt.json",
        "dress.json",
        "curved-panels.json",
        "two-panel.json",
    ] {
        let template = GarmentTemplate::load(&example(name)).unwrap();
        assert!(template.formulas.is_none(), "{name}");
        let written = serde_json::to_value(&template).unwrap();
        assert!(written.get("formulas").is_none(), "{name}");
        // An edit that has nothing to do with formulas adds none.
        if template.version == 2 {
            let edited = run(
                &template,
                Command::LayoutGroup {
                    panels: vec![template.panels[0].id.clone()],
                    delta: DVec2::new(0.001, 0.),
                },
            );
            assert!(
                serde_json::to_value(&edited)
                    .unwrap()
                    .get("formulas")
                    .is_none()
            );
        }
    }
    // Removing the last measurement leaves no trace in the file.
    let t = run(&shirt(), measurement("chest", 960.));
    assert!(t.formulas.is_some());
    let t = run(
        &t,
        Command::SetMeasurement {
            name: "chest".into(),
            value_mm: None,
        },
    );
    assert!(t.formulas.is_none());
    assert_eq!(
        serde_json::to_value(&t).unwrap(),
        serde_json::to_value(shirt()).unwrap()
    );
}

#[test]
fn grading_keeps_working_on_a_pattern_driven_by_formulas() {
    // Grade the hem's end point 10 mm wider a size, then drive the base hem by a formula.
    let mut t = shirt();
    let mut grading = grading::Grading::new("Sizes", &["S", "M", "L"], 1).unwrap();
    grading
        .set_step(
            &grading::Target::Point {
                panel: "front".into(),
                edge: "hem".into(),
            },
            DVec2::new(0.01, 0.),
        )
        .unwrap();
    t.grading = Some(grading);
    t.compile().unwrap();
    let large = |t: &GarmentTemplate| {
        let group = &t.grading.as_ref().unwrap().groups[0];
        let size = group.sizes.iter().find(|s| s.name == "L").unwrap();
        grading::apply::template_in_size(t, &group.id, &size.id).unwrap()
    };
    let base_before = hem(&t);
    let large_before = hem(&large(&t));
    assert!((large_before - base_before - 0.01).abs() < 1e-9);

    let mut drafted = run(&t, measurement("chest", 1000.));
    drafted = run(&drafted, formula("front", hem_width(), "chest / 2"));
    assert!((hem(&drafted) - 0.5).abs() < 1e-9);
    // The rule is still there, still a growth from the base size, and the larger size is the
    // new base plus that growth.
    assert_eq!(drafted.grading, t.grading);
    drafted.compile().unwrap();
    assert!((hem(&large(&drafted)) - 0.51).abs() < 1e-9);
    // And it follows the measurement.
    let wider = run(&drafted, measurement("chest", 1100.));
    assert!((hem(&wider) - 0.55).abs() < 1e-9);
    assert!((hem(&large(&wider)) - 0.56).abs() < 1e-9);
    wider.compile().unwrap();
}

#[test]
fn what_cannot_be_evaluated_or_cannot_hold_is_refused_and_changes_nothing() {
    let t = drafted();
    let refuse = |command: Command, expect: &str| {
        let error = authoring::apply(&t, command).err().unwrap_or_default();
        assert!(error.contains(expect), "expected '{expect}' in '{error}'");
    };
    // A name nobody defined, a variable defined by itself, a division by zero.
    refuse(formula("back", hem_width(), "hips / 2"), "hips");
    refuse(
        Command::SetVariable {
            name: "half".into(),
            formula: Some("half + 1".into()),
        },
        "defined by itself",
    );
    refuse(formula("back", hem_width(), "chest / (ease - 40)"), "");
    // A measurement a formula reads cannot be removed.
    refuse(
        Command::SetMeasurement {
            name: "chest".into(),
            value_mm: None,
        },
        "chest",
    );
    // Names the formulas could not read.
    refuse(measurement("2chest", 1.), "cannot name");
    refuse(measurement("half", 1.), "both a measurement and a variable");
    // A boundary that is not there, a point measured from itself.
    refuse(
        formula(
            "front",
            FormulaTarget::EdgeLength {
                edge: "collar".into(),
                moving: Moving::End,
            },
            "100",
        ),
        "collar",
    );
    refuse(
        formula(
            "front",
            FormulaTarget::PointY {
                point: "hem".into(),
                from: "hem".into(),
            },
            "100",
        ),
        "itself",
    );
    // A dart wider than half its height.
    refuse(measurement("chest", 4000.), "diamond dart");
    // Two rules on one quantity replace each other; two that fight are refused.
    let replaced = run(&t, formula("front", hem_width(), "half + 10"));
    assert_eq!(replaced.formulas.as_ref().unwrap().rules.len(), 4);
    assert!((hem(&replaced) - 0.51).abs() < 1e-9);
    refuse(
        formula(
            "front",
            FormulaTarget::EdgeLength {
                edge: "hem".into(),
                moving: Moving::End,
            },
            "half + 200",
        ),
        "cannot all hold",
    );
    // Removing a rule leaves the geometry where the rule put it.
    let freed = run(
        &t,
        Command::SetFormula {
            panel: "front".into(),
            target: hem_width(),
            formula: None,
        },
    );
    assert_eq!(freed.formulas.as_ref().unwrap().rules.len(), 3);
    assert!((hem(&freed) - 0.5).abs() < 1e-9);
    // A piece that is removed takes its rules with it.
    let without = run(
        &t,
        Command::RemovePanel {
            panel: "front".into(),
        },
    );
    assert!(without.formulas.as_ref().unwrap().rules.is_empty());
    // The model on its own: values, what a formula reads, and a cycle through two variables.
    let mut model = Formulas::default();
    model.measurements.insert("a".into(), 3.);
    model.variables.insert("b".into(), "a * 2".into());
    model.variables.insert("c".into(), "b + a".into());
    assert_eq!(model.value("c").unwrap(), 9.);
    assert_eq!(model.reads("c + 1").unwrap(), ["a", "b", "c"]);
    model.variables.insert("b".into(), "c".into());
    assert!(model.validate().is_err());
    let rule = Rule {
        panel: "front".into(),
        target: hem_width(),
        formula: "a".into(),
    };
    assert_eq!(
        serde_json::to_value(&rule).unwrap(),
        serde_json::json!({"panel": "front", "target": {"kind": "point_x", "point": "hem", "from": "side-left"}, "formula": "a"})
    );
}

#[test]
fn the_command_line_sets_measurements_and_writes_the_re_evaluated_template() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("drafted.json");
    drafted().save(&input).unwrap();
    let output = dir.path().join("wide.json");
    let run = |args: &[&std::ffi::OsStr]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_cloth-template"))
            .args(args)
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    // Without --set it reports and writes nothing.
    let (ok, out, err) = run(&["formulas".as_ref(), input.as_os_str()]);
    assert!(ok, "{err}");
    let report: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["measurements"]["chest"], 960.);
    assert_eq!(report["variables"]["half"]["value_mm"], 500.);
    assert_eq!(report["rules"].as_array().unwrap().len(), 4);
    assert_eq!(report["rules"][0]["value_mm"], 500.);
    assert!(report["rules"][0]["off_mm"].as_f64().unwrap() < 1e-6);
    assert!(!output.exists());

    let (ok, out, err) = run(&[
        "formulas".as_ref(),
        input.as_os_str(),
        "--set".as_ref(),
        "chest=1040".as_ref(),
        "--set".as_ref(),
        "ease=60".as_ref(),
        "--output".as_ref(),
        output.as_os_str(),
    ]);
    assert!(ok, "{err}");
    let report: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["variables"]["half"]["value_mm"], 550.);
    let written = GarmentTemplate::load(&output).unwrap();
    assert!((hem(&written) - 0.55).abs() < 1e-9);
    assert_eq!(written.formulas.as_ref().unwrap().measurements["ease"], 60.);
    // The input is untouched.
    assert!((hem(&GarmentTemplate::load(&input).unwrap()) - 0.5).abs() < 1e-9);

    // A value that cannot hold is an error, and nothing is written.
    let bad = dir.path().join("bad.json");
    let (ok, _, err) = run(&[
        "formulas".as_ref(),
        input.as_os_str(),
        "--set".as_ref(),
        "chest=4000".as_ref(),
        "--output".as_ref(),
        bad.as_os_str(),
    ]);
    assert!(!ok && err.contains("dart"), "{err}");
    assert!(!bad.exists());
}
