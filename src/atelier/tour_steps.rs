//! The steps of the workspace tour and where in them the person is. Dependency-free, so the
//! desktop overlay, `cloth-template tour` and the CPU tests share it.

/// The part of the workspace a step points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Board,
    View3d,
    Sewing,
    Simulate,
    Export,
}

pub struct Step {
    pub area: Area,
    pub title: &'static str,
    pub body: &'static str,
}

pub const STEPS: [Step; 5] = [
    Step {
        area: Area::Board,
        title: "2D pattern board",
        body: "Draw and edit the flat pieces here, at their real size. Start from the welcome card, a template or the Pen and Rectangle tools.",
    },
    Step {
        area: Area::View3d,
        title: "3D view",
        body: "The same pieces on the avatar. Drag to orbit, scroll to zoom, and drag a piece to arrange it round the body.",
    },
    Step {
        area: Area::Sewing,
        title: "Sewing",
        body: "Choose Sew, then click two boundaries, in either view, to join them.",
    },
    Step {
        area: Area::Simulate,
        title: "Simulate",
        body: "Space or this button drapes the garment on the avatar. Press it again to pause.",
    },
    Step {
        area: Area::Export,
        title: "Export",
        body: "Save the session files here. File › Export has patterns, meshes and the tech pack.",
    },
];

/// Where the person is in [`STEPS`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tour {
    at: usize,
}

impl Tour {
    pub fn index(self) -> usize {
        self.at
    }
    pub fn step(self) -> &'static Step {
        &STEPS[self.at]
    }
    pub fn is_first(self) -> bool {
        self.at == 0
    }
    pub fn is_last(self) -> bool {
        self.at + 1 == STEPS.len()
    }
    /// Goes on a step; false at the last one, where the tour is over.
    pub fn forward(&mut self) -> bool {
        let more = !self.is_last();
        self.at += usize::from(more);
        more
    }
    pub fn back(&mut self) {
        self.at = self.at.saturating_sub(1);
    }
}
