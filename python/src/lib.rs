//! `fashioncraft_sdk._native`: the Python binding of [`fashioncraft::sdk::Document`].
//!
//! JSON crosses the boundary as text, and the pure-Python package (`fashioncraft_sdk`) turns it
//! into dicts. Every call releases the interpreter lock while the engine works, and turns an
//! engine panic into a Python exception instead of aborting the interpreter.
//!
//! The shape (one engine object behind a mutex, JSON in and out, panics caught at the
//! boundary) is adapted from formfabric's `ffb-py` crate (Apache-2.0, Copyright 2026
//! NodeAgentc, Inc.); see THIRD_PARTY_NOTICES.md.
use fashioncraft::sdk::Document;
use pyo3::{create_exception, exceptions::PyException, prelude::*};
use std::{path::PathBuf, sync::Mutex};

create_exception!(
    _native,
    FashionCraftError,
    PyException,
    "An error from FashionCraft; its message starts with the protocol's error code."
);

fn panic_text(payload: Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

/// One editable garment and its CPU drape.
#[pyclass(module = "fashioncraft_sdk._native")]
struct Engine {
    doc: Mutex<Document>,
}

impl Engine {
    /// Run `f` on the document without the interpreter lock; engine errors and panics become
    /// `FashionCraftError`.
    fn with<T: Send>(
        &self,
        py: Python<'_>,
        f: impl FnOnce(&mut Document) -> Result<T, String> + Send,
    ) -> PyResult<T> {
        let result = py.detach(|| {
            let mut doc = self.doc.lock().unwrap_or_else(|e| e.into_inner());
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut doc)))
                .unwrap_or_else(|p| Err(format!("internal: {}", panic_text(p))))
        });
        result.map_err(FashionCraftError::new_err)
    }
}

fn parse(text: &str) -> Result<serde_json::Value, String> {
    serde_json::from_str(text).map_err(|e| format!("invalid_payload: {e}"))
}

#[pymethods]
impl Engine {
    #[new]
    fn new() -> PyResult<Self> {
        Ok(Self {
            doc: Mutex::new(Document::new().map_err(FashionCraftError::new_err)?),
        })
    }

    /// Send one raw protocol payload; returns the whole response envelope (never raises for a
    /// protocol error: `ok` is false and `error` says why).
    fn request(&self, py: Python<'_>, payload: &str) -> PyResult<String> {
        self.with(py, |doc| {
            let payload = parse(payload)?;
            Ok(doc.request(payload).to_string())
        })
    }

    /// Send `op` with the current guard and these extra fields; returns the response's data.
    fn guarded(&self, py: Python<'_>, op: &str, fields: &str) -> PyResult<String> {
        self.with(py, |doc| {
            let fields = parse(fields)?;
            doc.guarded(op, fields).map(|v| v.to_string())
        })
    }

    fn snapshot(&self, py: Python<'_>) -> PyResult<String> {
        self.with(py, |doc| doc.snapshot().map(|v| v.to_string()))
    }

    fn open_file(&self, py: Python<'_>, path: PathBuf) -> PyResult<String> {
        self.with(py, |doc| doc.open_file(&path).map(|v| v.to_string()))
    }

    fn save(&self, py: Python<'_>, path: PathBuf) -> PyResult<()> {
        self.with(py, |doc| doc.save(&path))
    }

    #[pyo3(signature = (steps, dt, threads))]
    fn simulate(&self, py: Python<'_>, steps: usize, dt: f64, threads: usize) -> PyResult<String> {
        self.with(py, |doc| doc.simulate(steps, dt, threads).map(|v| v.to_string()))
    }

    fn simulated_steps(&self, py: Python<'_>) -> PyResult<usize> {
        self.with(py, |doc| Ok(doc.simulated_steps()))
    }

    fn positions(&self, py: Python<'_>) -> PyResult<Vec<[f64; 3]>> {
        self.with(py, |doc| doc.positions())
    }

    fn export_obj(&self, py: Python<'_>, path: PathBuf) -> PyResult<()> {
        self.with(py, |doc| doc.export_obj(&path))
    }

    fn export_artifacts(&self, py: Python<'_>, dir: PathBuf) -> PyResult<()> {
        self.with(py, |doc| doc.export_artifacts(&dir))
    }
}

/// The version of this native module.
#[pyfunction]
fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Engine>()?;
    m.add("FashionCraftError", m.py().get_type::<FashionCraftError>())?;
    m.add_function(wrap_pyfunction!(version, m)?)?;
    Ok(())
}
