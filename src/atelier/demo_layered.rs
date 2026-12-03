//! The "layered" demo: a complete four-layer outfit on a body made to measure, for the
//! release video and the workspace screenshot.
//!
//!     FASHIONCRAFT_DEMO=layered [FASHIONCRAFT_DEMO_RECORD=1] [FASHIONCRAFT_DEMO_CLEAN=1] fashioncraft
//!
//! Five acts: a 178 cm man from the Create avatar window (its Quick and Measurements tabs);
//! boxer briefs, then a polo with a shirt collar worn over them; cargo trousers and a hooded
//! zip jacket over those, each garment in a column of its own on the 2D board and draped in
//! turn; the 2D↔3D hover highlight and the Body comfort X-ray; the Relaxed pose and the
//! board's workshop details. Every garment comes from a [`GarmentSpec`] compiled on this
//! computer: no network, no Assistant. Recorded (`FASHIONCRAFT_DEMO_RECORD=1`), the window
//! closes once the demo has finished. A demo window never saves its preferences.
use super::demo::{Step, Target, act, caption, click, guard, until};
use super::*;
use crate::render::PresetView;
use fashioncraft::{
    avatar_look::{self, LookChoice},
    avatar_maker::{MacroBody, MacroTargets},
    garment_spec::{
        Collar, FrontOpening, GarmentSpec, HemBand, Kind, Length, PlacketSpec, Pockets, Pouch,
        SleeveStyle, Straps, UnderwearStyle,
    },
};
use std::{cell::Cell, rc::Rc};

/// How tall the demo's avatar is made, centimetres.
pub(super) const HEIGHT_CM: f64 = 178.;

/// The library's "Man · medium" settings and look, made 178 cm tall.
pub(super) fn man() -> Result<(MacroBody, LookChoice), String> {
    let preset = avatar_look::PRESETS
        .iter()
        .find(|p| p.name == "Man · medium")
        .ok_or("the library has no \"Man · medium\"")?;
    let mut body = (preset.body)();
    body.height = MacroTargets::bundled()?.height_for(&body, HEIGHT_CM)?;
    Ok((body, preset.look))
}

/// The four garments, innermost first, with the word each is worn over the others as.
pub(super) fn layers() -> [(&'static str, GarmentSpec); 4] {
    [
        (
            "underwear",
            GarmentSpec {
                kind: Kind::Underwear,
                underwear: Some(UnderwearStyle::BoxerBriefs),
                pouch: Some(Pouch::Contoured),
                color_rgb: Some([48, 52, 60]),
                ..Default::default()
            },
        ),
        (
            "polo",
            GarmentSpec {
                kind: Kind::Polo,
                collar: Some(Collar::ShirtCollar),
                front_opening: Some(FrontOpening::Placket),
                placket: Some(PlacketSpec {
                    buttons: Some(3),
                    ..Default::default()
                }),
                color_rgb: Some([236, 233, 226]),
                ..Default::default()
            },
        ),
        (
            "trousers",
            GarmentSpec {
                kind: Kind::Trousers,
                pockets: Some(Pockets::Cargo),
                hem_band: Some(HemBand::Waistband),
                color_rgb: Some([112, 104, 82]),
                ..Default::default()
            },
        ),
        (
            "jacket",
            GarmentSpec {
                kind: Kind::Jacket,
                length: Some(Length::Waist),
                straps: Straps::LongSleeves,
                sleeve_style: Some(SleeveStyle::SetIn),
                collar: Some(Collar::Hood),
                front_opening: Some(FrontOpening::Zip),
                color_rgb: Some([42, 58, 82]),
                ..Default::default()
            },
        ),
    ]
}

/// The avatar's height, metres: its surface from the floor to the top of the head.
fn avatar_height(a: &Atelier) -> f64 {
    let (lo, hi) = a
        .scene
        .collider
        .surface
        .vertices
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v.y), hi.max(v.y))
        });
    hi - lo
}

/// Whether the cloth hangs on the 1.78 m body, settled and whole: every position finite, no
/// simulation error, the cloth's centre between the knees and the chest (`centre` metres) and
/// nothing on the floor.
fn worn(a: &Atelier, centre: std::ops::Range<f64>) -> bool {
    let x = &a.scene.state.x;
    if x.is_empty() || a.simulation_error.is_some() || x.iter().any(|p| !p.is_finite()) {
        return false;
    }
    let mean = x.iter().map(|p| p.y).sum::<f64>() / x.len() as f64;
    let lowest = x.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    centre.contains(&mean) && lowest > 0.01
}

/// Where each garment's pieces start in the piece list, innermost first (pieces are added at
/// the end): filled in as the garments are added.
type Starts = Rc<Cell<[usize; 4]>>;

/// The middle of outline edge `edge` of the first piece of garment `layer`, on screen.
fn edge(starts: &Starts, layer: usize, edge: usize) -> Target {
    let starts = starts.clone();
    Target::Find(Box::new(move |a: &Atelier| {
        let i = starts.get()[layer];
        let panel = a.project.template.panels.get(i)?;
        let poly = panel.polygon.as_ref()?;
        let points = poly.edge_points(edge % poly.edges.len().max(1)).ok()?;
        let middle = *points.get(points.len() / 2)?;
        a.board_point_screen(i, middle)
    }))
}

/// The middle of the 2D board.
fn board_middle() -> Target {
    Target::Find(Box::new(|a: &Atelier| {
        a.authoring.selection.board_rect.map(|r| r.center())
    }))
}

/// Frame every piece on the 2D board (Home, with the pointer over it).
fn frame_board(s: &mut Vec<Step>) {
    s.extend([
        Step::Hover(board_middle()),
        Step::Key(egui::Key::Home, egui::Modifiers::NONE),
        Step::Wait(0.8),
    ]);
}

/// Simulate for `seconds`, then pause.
fn simulate(s: &mut Vec<Step>, seconds: f64) {
    s.extend([
        click("toolbar.simulate"),
        Step::Wait(seconds),
        click("toolbar.simulate"),
        Step::Wait(0.6),
    ]);
}

/// Wear garment `k` of [`layers`] over what is on the body (the first replaces the empty
/// project), noting where its pieces start.
fn wear(s: &mut Vec<Step>, starts: &Starts, k: usize) {
    let (word, spec) = layers()[k].clone();
    let noted = starts.clone();
    s.push(act(&format!("garment_spec: the {word}"), move |a, _| {
        let before = if k == 0 {
            0
        } else {
            a.project.template.panels.len()
        };
        a.agent_spec(&spec, k > 0)?;
        let mut at = noted.get();
        at[k] = before;
        noted.set(at);
        Ok(())
    }));
    s.push(until(
        &format!("the {word}'s pieces are on the board"),
        {
            let starts = starts.clone();
            move |a| a.project.template.panels.len() > starts.get()[k]
        },
        3.,
    ));
}

/// Nothing starts inside other cloth or the body: a solver accepts the drape as it is.
fn clean_start(what: &str) -> Step {
    guard(what, |a| a.start_problem().is_none())
}

pub(super) fn layered() -> Vec<Step> {
    let starts: Starts = Rc::new(Cell::new([0; 4]));
    let avatar_before = Rc::new(std::cell::RefCell::new(std::path::PathBuf::new()));
    let mut s = vec![
        Step::CloseWhenRecorded,
        act(
            "start from the default workspace, dark, in English",
            |a, ctx| {
                a.prefs.workspace = Default::default();
                a.prefs.garment_display = Default::default();
                a.prefs.pattern_display = Default::default();
                a.prefs.theme = settings::ThemeChoice::Dark;
                a.prefs.language = i18n::Language::English;
                settings::apply(ctx, &a.prefs);
                a.clean_view = false;
                a.camera.yaw = PresetView::Front.angles().0;
                a.dispatch_command(commands::CommandId::SplitView, ctx)
            },
        ),
        Step::Wait(1.0),
        Step::Record(true),
        Step::Wait(1.0),
        // Act 1: a body made to measure.
        caption("A body made to measure: 178 cm"),
        click("menu:File"),
        click("cmd:file.new"),
        Step::Wait(0.8),
        act("note the avatar there", {
            let before = avatar_before.clone();
            move |a, _| {
                *before.borrow_mut() = a.project.avatar_path.clone();
                Ok(())
            }
        }),
        click("menu:Avatar"),
        click("cmd:avatar.makehuman"),
        until(
            "the Create avatar window is open",
            |a| a.authoring.avatar_maker.open,
            3.,
        ),
        Step::Wait(0.8),
        act("a man, 178 cm (the Quick tab's sliders)", |a, _| {
            let (body, look) = man()?;
            a.authoring.avatar_maker.set(body, look);
            Ok(())
        }),
        click("avatar.maker.tab.quick"),
        Step::Wait(2.0),
        click("avatar.maker.tab.measurements"),
        until(
            "the Measurements tab",
            |a| a.authoring.avatar_maker.tab() == super::avatar_maker_ui::MakerTab::Measurements,
            2.,
        ),
        Step::Wait(2.5),
        click("avatar.maker.make"),
        Step::Wait(1.0),
        click("avatar.confirm"),
        until(
            "the made avatar is in place",
            {
                let before = avatar_before.clone();
                move |a| {
                    a.project.avatar_path != *before.borrow()
                        && avatar_look::look_file(&a.project.avatar_path).is_some()
                }
            },
            30.,
        ),
        act("close the Create avatar window", |a, _| {
            a.authoring.avatar_maker.open = false;
            Ok(())
        }),
        guard("the avatar is 1.78 m tall", |a| {
            (avatar_height(a) - HEIGHT_CM / 100.).abs() < 0.015
        }),
        click("header.3d.fit"),
        Step::Wait(1.0),
        // Act 2: boxer briefs, then a polo over them.
        caption("Layer 1: boxer briefs with a contoured pouch"),
    ];
    wear(&mut s, &starts, 0);
    frame_board(&mut s);
    simulate(&mut s, 3.5);
    s.extend([
        guard("the boxer briefs sit on the hips", |a| worn(a, 0.6..1.15)),
        clean_start("the boxer briefs start nothing inside the body"),
        caption("Layer 2: a polo with a shirt collar, worn over them"),
    ]);
    wear(&mut s, &starts, 1);
    frame_board(&mut s);
    simulate(&mut s, 7.0);
    s.extend([
        guard("the polo hangs on the body", |a| worn(a, 0.8..1.5)),
        clean_start("two layers, nothing inside other cloth"),
        // Act 3: cargo trousers and a hooded zip jacket.
        caption("Layer 3: cargo trousers"),
    ]);
    wear(&mut s, &starts, 2);
    frame_board(&mut s);
    simulate(&mut s, 8.0);
    s.extend([
        guard("the trousers hang on the body", |a| worn(a, 0.6..1.4)),
        clean_start("three layers, nothing inside other cloth"),
        caption("Layer 4: a hooded zip jacket over everything"),
    ]);
    wear(&mut s, &starts, 3);
    frame_board(&mut s);
    s.push(click("header.3d.fit"));
    simulate(&mut s, 10.0);
    s.extend([
        guard("four layers hang on the body", |a| worn(a, 0.6..1.5)),
        clean_start("four layers, nothing inside other cloth or the body"),
        // Act 4: hover sync and the Body comfort X-ray.
        caption("Hover a piece in 2D: it lights up in 3D"),
    ]);
    for layer in 0..4 {
        for k in [0, 2] {
            s.extend([Step::Hover(edge(&starts, layer, k)), Step::Wait(0.7)]);
        }
    }
    s.extend([
        Step::Hover(board_middle()),
        caption("Body comfort (X-ray): contact pressure in nine zones"),
        act("Body comfort on, its panel in front", |a, ctx| {
            a.dispatch_command(commands::CommandId::BodyComfortMap, ctx)?;
            a.prefs.workspace.dock.focus(dock::PanelId::BodyComfort);
            Ok(())
        }),
        until(
            "the X-ray view is on",
            |a| a.prefs.garment_display.body_comfort,
            2.,
        ),
        Step::Wait(1.0),
        Step::Orbit(70., 6.),
        Step::Wait(2.0),
        Step::Orbit(-70., 4.),
        act("Body comfort off: shaded cloth again", |a, ctx| {
            a.dispatch_command(commands::CommandId::BodyComfortMap, ctx)
        }),
        until(
            "the X-ray view is off",
            |a| !a.prefs.garment_display.body_comfort,
            2.,
        ),
        Step::Wait(0.8),
        // Act 5: the Relaxed pose and the board's details.
        caption("Relaxed pose: the four layers follow the arms"),
        act("pose: Relaxed (the cloth follows the body)", |a, _| {
            let mut pose = a.current_pose()?;
            pose.pose = fashioncraft::avatar_rig::preset("Relaxed").ok_or("no Relaxed pose")?;
            if a.begin_pose_transition(pose) {
                Ok(())
            } else {
                Err(a.status.clone())
            }
        }),
        until(
            "the avatar is in the Relaxed pose",
            |a| {
                a.project
                    .avatar_pose
                    .as_ref()
                    .zip(fashioncraft::avatar_rig::preset("Relaxed"))
                    .is_some_and(|(p, relaxed)| p.pose == relaxed)
            },
            40.,
        ),
        Step::Wait(4.5),
        click("toolbar.simulate"),
        Step::Wait(0.6),
        guard("four layers on the relaxed body", |a| worn(a, 0.6..1.5)),
        caption("Workshop details: grain lines and seam numbers"),
        act("show grain lines and seam numbers on the board", |a, _| {
            a.prefs.pattern_display.grain = true;
            a.prefs.pattern_display.seam_chips = true;
            a.prefs.pattern_display.names = true;
            Ok(())
        }),
        Step::Wait(1.0),
        Step::Scroll(edge(&starts, 1, 0), -360.),
        Step::Wait(2.5),
        Step::Scroll(edge(&starts, 1, 0), 360.),
        Step::Wait(0.6),
    ]);
    frame_board(&mut s);
    s.extend([
        caption(""),
        click("header.3d.fit"),
        Step::Wait(0.6),
        Step::Orbit(-35., 5.),
        Step::Wait(1.5),
        Step::Record(false),
    ]);
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use fashioncraft::{
        agent_build,
        authoring::clipboard,
        avatar::SurfaceMesh,
        garment::{CompiledGarment, GarmentTemplate},
        garment_spec,
        model::State,
        vbd,
    };
    use glam::{DVec2, DVec3};
    use std::sync::Arc;

    /// The demo's outfit as far as it has been put on.
    struct Outfit {
        surface: SurfaceMesh,
        template: GarmentTemplate,
        garment: Arc<CompiledGarment>,
        state: State,
        /// Each garment's box on the 2D board, innermost first.
        columns: Vec<(DVec2, DVec2)>,
        /// Where each garment's pieces start in the piece list.
        starts: Vec<usize>,
    }

    /// The 178 cm man of the demo, made as the Create avatar window makes him.
    fn man_made() -> (SurfaceMesh, garment_spec::Body) {
        let (settings, _) = man().unwrap();
        let made = MacroTargets::bundled().unwrap().make(&settings).unwrap();
        let (lo, hi) = made
            .surface
            .vertices
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v.y), hi.max(v.y))
            });
        assert!(
            ((hi - lo) - HEIGHT_CM / 100.).abs() < 0.01,
            "{:.3} m tall",
            hi - lo
        );
        let body = garment_spec::Body::measure(&made.surface, &made.joints).unwrap();
        (made.surface, body)
    }

    /// The first `count` garments of [`layers`], each worn over the ones before with
    /// `wear_over` as the demo's acts do; before each is added, the outfit so far drapes
    /// `drape` steps on the CPU (the demo simulates each garment in turn).
    fn dress(count: usize, drape: usize) -> Outfit {
        let (surface, body) = man_made();
        let axis = surface.vertices.iter().copied().sum::<DVec3>() / surface.vertices.len() as f64;
        let contact = vbd::VbdSettings::default().contact;
        let built = |spec: &GarmentSpec| {
            garment_spec::compile(spec, &body, Some(&surface.vertices))
                .unwrap_or_else(|e| panic!("{spec:?}: {e}"))
                .template
        };
        let mut garments = layers().into_iter().take(count);
        let (_, first) = garments.next().unwrap();
        let template = built(&first);
        let garment = Arc::new(template.compile().unwrap());
        let state = garment.initial_state.clone();
        let all = |t: &GarmentTemplate, from: usize| -> Vec<String> {
            t.panels[from..].iter().map(|p| p.id.clone()).collect()
        };
        let mut outfit = Outfit {
            columns: vec![clipboard::layout_bounds(&template, &all(&template, 0)).unwrap()],
            starts: vec![0],
            surface: surface.clone(),
            template,
            garment,
            state,
        };
        for (word, spec) in garments {
            if drape > 0 {
                let mut solver = vbd::VbdSolver::new(
                    outfit.garment.clone(),
                    Some(&outfit.surface),
                    &outfit.state,
                )
                .unwrap();
                for _ in 0..drape {
                    solver
                        .step(&mut outfit.state, &vbd::VbdSettings::default(), None)
                        .unwrap();
                }
            }
            let incoming = built(&spec);
            let Outfit {
                surface,
                garment,
                state,
                ..
            } = &outfit;
            let (build, push) = agent_build::wear_over(
                &outfit.template,
                &incoming,
                word,
                axis,
                true,
                &mut |edit, added| {
                    agent_build::starts_clear(edit, added, garment, state, surface, &contact)
                },
            )
            .unwrap_or_else(|e| panic!("the {word}: {e}"));
            assert!(push <= 0.08, "the {word} pushed {push} m out");
            let edit = agent_build::compose(&outfit.template, &build.commands).unwrap();
            outfit.state = edit.state_keeping_drape(&outfit.garment, &outfit.state);
            outfit.garment = Arc::new(edit.garment.clone());
            let before = outfit.template.panels.len();
            outfit.template = agent_build::applied(&outfit.template, &build).unwrap();
            assert_eq!(outfit.template.panels.len(), before + incoming.panels.len());
            outfit.starts.push(before);
            outfit.columns.push(
                clipboard::layout_bounds(&outfit.template, &all(&outfit.template, before)).unwrap(),
            );
        }
        outfit
    }

    /// Each garment lies to the right of the one before on the 2D board, and every seam joins
    /// pieces of one garment.
    fn columns_apart(outfit: &Outfit) {
        for (k, pair) in outfit.columns.windows(2).enumerate() {
            let ((_, left_hi), (right_lo, _)) = (pair[0], pair[1]);
            assert!(
                left_hi.x < right_lo.x,
                "column {} ends at x = {:.3} m, column {} starts at {:.3} m",
                k + 1,
                left_hi.x,
                k + 2,
                right_lo.x
            );
        }
        let t = &outfit.template;
        let garment_of = |i: usize| outfit.starts.iter().filter(|&&from| from <= i).count();
        for s in &t.seams {
            let pieces: Vec<usize> = s
                .references()
                .map(|r| t.panels.iter().position(|p| p.id == r.panel).unwrap())
                .collect();
            assert!(
                pieces
                    .windows(2)
                    .all(|w| garment_of(w[0]) == garment_of(w[1])),
                "seam {} joins two garments",
                s.id
            );
        }
    }

    /// No cloth starts inside other cloth or the body, every surface a little apart.
    fn starts_clear(garment: &Arc<CompiledGarment>, surface: &SurfaceMesh, state: &State) {
        let contact = vbd::VbdSettings::default().contact;
        let mut solver = vbd::VbdSolver::new(garment.clone(), Some(surface), state)
            .unwrap_or_else(|e| panic!("it starts intersecting: {e}"));
        let x = solver.world.positions(&state.x);
        let found = solver
            .world
            .detect(&x, 2. * contact.radius, &contact)
            .unwrap();
        assert!(found.minimum_distance > 1e-6, "{}", found.minimum_distance);
    }

    /// The demo's four garments on its 178 cm man, quickly: boxer briefs, the polo and the
    /// cargo trousers worn over each other as laid out (not draped) start clear; the jacket
    /// starts clear of the body on its own; and worn over the three, each garment lays out in
    /// a column of its own on the 2D board. (A garment wrapped round the torso cannot start
    /// clear of layers still laid out flat beside the body: the demo drapes each in turn, which
    /// `the_layered_outfit_drapes_in_turn` checks on the CPU, slowly.)
    #[test]
    fn the_layered_outfit_lays_out_in_columns_and_starts_clear() {
        let three = dress(3, 0);
        starts_clear(&three.garment, &three.surface, &three.state);
        let (surface, body) = man_made();
        let jacket = garment_spec::compile(&layers()[3].1, &body, Some(&surface.vertices))
            .unwrap()
            .template;
        assert!(jacket.panels.iter().any(|p| p.id.starts_with("hood")));
        let alone = Arc::new(jacket.compile().unwrap());
        starts_clear(&alone, &surface, &alone.initial_state);
        // The jacket's column, whatever it needs to start clear in 3D.
        let (build, _) = agent_build::wear_over(
            &three.template,
            &jacket,
            "jacket",
            DVec3::ZERO,
            true,
            &mut |_, _| true,
        )
        .unwrap();
        let mut four = three;
        let before = four.template.panels.len();
        four.template = agent_build::applied(&four.template, &build).unwrap();
        let ids: Vec<String> = four.template.panels[before..]
            .iter()
            .map(|p| p.id.clone())
            .collect();
        four.starts.push(before);
        four.columns
            .push(clipboard::layout_bounds(&four.template, &ids).unwrap());
        assert_eq!(four.columns.len(), 4);
        columns_apart(&four);
    }

    /// The demo's acts on the CPU: each garment drapes before the next is worn over it, the
    /// jacket last; the four start clear together. Minutes on the CPU, so not in the default
    /// suite: `cargo test --features desktop --bin fashioncraft -- --ignored drapes_in_turn`.
    #[test]
    #[ignore = "drapes four garments on the CPU: minutes"]
    fn the_layered_outfit_drapes_in_turn() {
        let started = std::time::Instant::now();
        let four = dress(4, 120);
        assert_eq!(four.columns.len(), 4);
        columns_apart(&four);
        starts_clear(&four.garment, &four.surface, &four.state);
        eprintln!(
            "four layers draped in turn and started clear in {:.0} s",
            started.elapsed().as_secs_f64()
        );
    }
}
