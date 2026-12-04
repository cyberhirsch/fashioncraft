//! The tour's steps and movement, shared with the desktop overlay, and the headless listing.
#[path = "../src/atelier/tour_steps.rs"]
mod tour_steps;

use std::process::Command;
use tour_steps::{Area, STEPS, Tour};

#[test]
fn the_tour_visits_each_area_once_and_goes_back_and_forth() {
    assert_eq!(
        STEPS.map(|s| s.area),
        [
            Area::Board,
            Area::View3d,
            Area::Sewing,
            Area::Simulate,
            Area::Export
        ]
    );
    let mut tour = Tour::default();
    tour.back();
    assert!(tour.is_first() && tour.index() == 0);
    for i in 1..STEPS.len() {
        assert!(tour.forward());
        assert_eq!(tour.index(), i);
    }
    assert!(tour.is_last() && !tour.forward());
    tour.back();
    assert_eq!(tour.step().area, Area::Simulate);
}

#[test]
fn the_command_line_lists_the_steps() {
    let out = Command::new(env!("CARGO_BIN_EXE_cloth-template"))
        .arg("tour")
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    for (i, step) in STEPS.iter().enumerate() {
        assert!(
            text.contains(&format!("{}. {}", i + 1, step.title)),
            "{text}"
        );
        assert!(text.contains(step.body));
    }
}
