//! `add_trim`, `place_graphic` and `attach_prop_3d` from the outside: the engines build one
//! undoable change each, and what they place compiles and draws on the cloth. CPU only.
use fashioncraft::agent_build::{self, Build};
use fashioncraft::authoring::{self, Command};
use fashioncraft::garment::GarmentTemplate;
use fashioncraft::garment::presets::{TshirtMeasurements, tshirt};
use fashioncraft::garment::trims::{self, TrimKind};
use serde_json::json;

fn shirt() -> GarmentTemplate {
    tshirt(&TshirtMeasurements::default(), 1).unwrap()
}

/// Applies the build's commands one at a time, as the window records them as one change.
fn apply(template: &GarmentTemplate, build: &Build) -> GarmentTemplate {
    agent_build::applied(template, build).unwrap()
}

#[test]
fn stripes_a_patch_and_a_speaker_land_on_the_cloth_and_draw() {
    let mut t = shirt();
    let front = t.panels[0].id.clone();
    let stripes = agent_build::add_trim(
        &t,
        &json!({"piece": front, "kind": "piping", "segment": "sleeve-top-right",
                "count": 3, "spacing_cm": 1.5, "diameter_cm": 0.5}),
    )
    .unwrap();
    assert_eq!(stripes.commands.len(), 3);
    assert!(
        stripes
            .commands
            .iter()
            .all(|c| matches!(c, Command::SetTrim { .. }))
    );
    t = apply(&t, &stripes);
    let patch = agent_build::place_graphic(
        &t,
        &json!({"piece": front, "anchor": "upper_left", "width_cm": 7}),
        "image_1",
        (256, 256),
    )
    .unwrap();
    assert!(matches!(patch.commands[..], [Command::SetGraphic { .. }]));
    t = apply(&t, &patch);
    let speaker = agent_build::attach_prop(
        &t,
        &json!({"piece": front, "primitive": "speaker_cone", "anchor": "lower_centre",
                "name": "Belly speaker", "diameter_cm": 6}),
        None,
    )
    .unwrap();
    t = apply(&t, &speaker);
    assert_eq!((t.trims.len(), t.graphics.len()), (4, 1));

    let garment = t.compile().unwrap();
    let x = &garment.initial_state.x;
    // Every trim draws something: the stripes' tubes, the speaker's triangles.
    let drawn = trims::trim_triangles(&t.trims, &garment, x);
    assert!(drawn.len() > 3 * 8, "{} triangles", drawn.len());
    let object = t
        .trims
        .iter()
        .find(|trim| matches!(trim.kind, TrimKind::Object { .. }))
        .unwrap();
    assert!(
        !trims::trim_triangles(std::slice::from_ref(object), &garment, x).is_empty(),
        "the speaker has a place on the compiled cloth"
    );
    // The patch lands on the piece's triangles.
    let flat = t.graphics[0].graphic_triangles(&garment, x, false).unwrap();
    assert!(!flat.is_empty());
}

#[test]
fn a_trim_build_is_one_undo_step_made_of_valid_edits() {
    let t = shirt();
    let build = agent_build::add_trim(
        &t,
        &json!({"piece": t.panels[0].id, "kind": "topstitch", "segment": "hem", "count": 2,
                "rows": 2}),
    )
    .unwrap();
    // The same list applied through `compose` is a single edit: one history entry.
    let edit = agent_build::compose(&t, &build.commands).unwrap();
    assert_eq!(edit.template.trims.len(), 2);
    for trim in &edit.template.trims {
        trim.validate().unwrap();
    }
    // And each command alone is accepted by the authoring layer in order.
    let mut step = t.clone();
    for command in &build.commands {
        step = authoring::apply(&step, command.clone()).unwrap().template;
    }
    assert_eq!(step.trims, edit.template.trims);
}

#[test]
fn the_three_tools_are_offered_to_every_agent() {
    let names: Vec<&str> = fashioncraft::agent::tools()
        .iter()
        .map(|t| t.name)
        .collect();
    for tool in ["add_trim", "place_graphic", "attach_prop_3d"] {
        assert!(names.contains(&tool), "{tool}");
    }
}
