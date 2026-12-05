//! The engine behind the Python SDK (`python/`, module `fashioncraft_sdk`): one editable
//! garment, driven through the local authoring protocol of [`crate::session_protocol`], plus the
//! two things that protocol deliberately leaves out: a CPU simulation of the resident template
//! and file export. CPU only; no egui, no wgpu, no window.
//!
//! Every edit goes through [`Session::handle_line`], so a script gets exactly the protocol's
//! validation, guards, history and error codes. This module only fills in the guard from the
//! current identity and revision, and reads and writes files the caller names.
//!
//! The simulation is the template-only reference solver that `cloth-template simulate` runs
//! (no avatar, no GPU): [`ReferenceSolver::step_garment`] on the compiled template. It belongs
//! to one document revision; any edit, undo, redo or reopen discards it, and the next
//! [`Document::simulate`] starts again from the compiled template's initial state.
use crate::{
    garment::{CompiledGarment, GarmentTemplate, export},
    model::State,
    session_protocol::{PROTOCOL, Session},
    solver::{ReferenceSolver, SolverSettings},
};
use serde_json::{Value, json};
use std::path::Path;

/// Most simulation steps one call may run.
pub const MAX_STEPS: usize = 100_000;
/// Most CPU threads one simulation may use.
pub const MAX_THREADS: usize = 64;

/// A simulated state that belongs to one document revision.
struct Simulated {
    session: String,
    revision: u64,
    garment: CompiledGarment,
    state: State,
    steps: usize,
    converged_steps: usize,
}

/// One editable garment and, optionally, its simulated drape.
pub struct Document {
    session: Session,
    simulated: Option<Simulated>,
    next_request: u64,
}

impl Document {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            session: Session::new().map_err(|e| e.to_string())?,
            simulated: None,
            next_request: 0,
        })
    }

    /// Send one protocol payload (`{"op": ...}`) and return the full response envelope.
    pub fn request(&mut self, payload: Value) -> Value {
        self.next_request += 1;
        let line = json!({"protocol":PROTOCOL,"protocolVersion":1,
            "requestId":format!("sdk-{}", self.next_request),"payload":payload})
        .to_string();
        self.session.handle_line(&line)
    }

    /// The guard naming the current identity and revision.
    pub fn guard(&self) -> Value {
        json!({"documentSession":self.session.document_session(),
            "expectedRevision":self.session.revision()})
    }

    /// Send `op` with the current guard plus `fields`; the response's `data`, or its error as
    /// `"code: detail"`.
    pub fn guarded(&mut self, op: &str, fields: Value) -> Result<Value, String> {
        let mut payload = json!({"op":op,"guard":self.guard()});
        if let Value::Object(extra) = fields {
            for (key, value) in extra {
                payload[key] = value;
            }
        }
        let response = self.request(payload);
        data(response)
    }

    pub fn snapshot(&mut self) -> Result<Value, String> {
        data(self.request(json!({"op":"snapshot"})))
    }

    /// Open a native template file (v1 or v2) as a fresh document.
    pub fn open_file(&mut self, path: &Path) -> Result<Value, String> {
        let template =
            GarmentTemplate::load(path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.open(&template)
    }

    pub fn open(&mut self, template: &GarmentTemplate) -> Result<Value, String> {
        let template = serde_json::to_value(template).map_err(|e| e.to_string())?;
        self.guarded("open", json!({"template":template}))
    }

    /// Apply one protocol command (`{"kind": ..., ...}`) as an undoable edit.
    pub fn edit(&mut self, command: Value) -> Result<Value, String> {
        self.guarded("edit", json!({"command":command}))
    }

    pub fn undo(&mut self) -> Result<Value, String> {
        self.guarded("undo", json!({}))
    }

    pub fn redo(&mut self) -> Result<Value, String> {
        self.guarded("redo", json!({}))
    }

    pub fn template(&self) -> Option<&GarmentTemplate> {
        self.session.template()
    }

    fn resident(&self) -> Result<&GarmentTemplate, String> {
        self.template()
            .ok_or_else(|| "no_document: Open a native template first".to_owned())
    }

    /// Write the resident template as a native template file (validated first).
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.resident()?.save(path)
    }

    fn current(&self) -> Option<&Simulated> {
        self.simulated.as_ref().filter(|s| {
            s.session == self.session.document_session() && s.revision == self.session.revision()
        })
    }

    /// Advance the resident template's drape by `steps` steps of `dt` seconds on `threads` CPU
    /// threads, continuing an earlier run of the same revision. Returns a report: steps run in
    /// total, how many converged, the seam gap before and after, and the last step's metrics.
    pub fn simulate(&mut self, steps: usize, dt: f64, threads: usize) -> Result<Value, String> {
        if !(1..=MAX_STEPS).contains(&steps) {
            return Err(format!("steps must be 1..={MAX_STEPS}"));
        }
        if !(1..=MAX_THREADS).contains(&threads) {
            return Err(format!("threads must be 1..={MAX_THREADS}"));
        }
        let settings = SolverSettings {
            dt,
            ..Default::default()
        };
        settings.validate()?;
        let mut run = match self.simulated.take().filter(|s| {
            s.session == self.session.document_session() && s.revision == self.session.revision()
        }) {
            Some(run) => run,
            None => {
                let garment = self.resident()?.compile()?;
                let state = garment.initial_state.clone();
                Simulated {
                    session: self.session.document_session(),
                    revision: self.session.revision(),
                    garment,
                    state,
                    steps: 0,
                    converged_steps: 0,
                }
            }
        };
        let initial_gap = run.garment.max_seam_gap(&run.state.x);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .map_err(|e| e.to_string())?;
        let mut last = None;
        let result = pool.install(|| -> Result<(), String> {
            for _ in 0..steps {
                let metrics =
                    ReferenceSolver::step_garment(&run.garment, &mut run.state, &settings, None)?;
                run.steps += 1;
                run.converged_steps += usize::from(metrics.converged);
                last = Some(metrics);
            }
            Ok(())
        });
        let report = json!({"backend":"cpu-f64","threads":threads,"dt":dt,
            "steps":run.steps,"convergedSteps":run.converged_steps,"time":run.state.time,
            "seamGapBefore":initial_gap,"seamGapAfter":run.garment.max_seam_gap(&run.state.x),
            "vertices":run.state.x.len(),"lastStep":last,"warnings":run.garment.warnings});
        // A failed step leaves the state as the solver left it; keep it so it can be inspected
        // and exported, but report the failure.
        self.simulated = Some(run);
        result.map(|()| report)
    }

    /// Steps simulated on the current revision (0 when the drape is the initial state).
    pub fn simulated_steps(&self) -> usize {
        self.current().map_or(0, |s| s.steps)
    }

    /// Vertex positions in metres: the simulated drape, or the initial state when the current
    /// revision has not been simulated.
    pub fn positions(&self) -> Result<Vec<[f64; 3]>, String> {
        Ok(match self.current() {
            Some(run) => run.state.x.iter().map(|p| p.to_array()).collect(),
            None => self
                .resident()?
                .compile()?
                .initial_state
                .x
                .iter()
                .map(|p| p.to_array())
                .collect(),
        })
    }

    fn with_drape<T>(
        &self,
        f: impl FnOnce(&GarmentTemplate, &CompiledGarment, &State) -> Result<T, String>,
    ) -> Result<T, String> {
        let template = self.resident()?;
        match self.current() {
            Some(run) => f(template, &run.garment, &run.state),
            None => {
                let garment = template.compile()?;
                f(template, &garment, &garment.initial_state)
            }
        }
    }

    /// Write the drape (or the initial state) as an OBJ in metres, one group per panel, with
    /// the rest pattern as UVs.
    pub fn export_obj(&self, path: &Path) -> Result<(), String> {
        self.with_drape(|_, garment, state| {
            std::fs::write(path, export::obj(garment, state))
                .map_err(|e| format!("{}: {e}", path.display()))
        })
    }

    /// Write the same artifact folder as `cloth-template simulate`: `cloth.obj`, the pattern
    /// SVGs, grain guides, fibre frames and `template.json`.
    pub fn export_artifacts(&self, dir: &Path) -> Result<(), String> {
        self.with_drape(|template, garment, state| {
            export::write_artifacts(template, garment, state, dir).map_err(|e| e.to_string())
        })
    }
}

/// A response's `data`, or its error as `"code: detail"`.
fn data(response: Value) -> Result<Value, String> {
    if response["ok"] == true {
        Ok(response["data"].clone())
    } else {
        Err(format!(
            "{}: {}",
            response["error"]["code"].as_str().unwrap_or("error"),
            response["error"]["detail"].as_str().unwrap_or("")
        ))
    }
}
