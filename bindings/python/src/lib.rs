//! The part of the Python package in Rust. `python/downspout/__init__.py` is what people call.

use std::{path::PathBuf, time::Duration};

use nafru_downspout::{Download, Error};
use pyo3::{create_exception, exceptions::PyValueError, prelude::*};

create_exception!(downspout, DownloadError, pyo3::exceptions::PyOSError, "The download did not work.");
create_exception!(downspout, Stopped, DownloadError, "The download was stopped.");
create_exception!(downspout, ChecksumError, DownloadError, "The file is not the expected one.");

fn explain(error: Error) -> PyErr {
    let text = error.to_string();
    match error {
        Error::Invalid(_) => PyValueError::new_err(text),
        Error::Stopped => Stopped::new_err(text),
        Error::Checksum { .. } => ChecksumError::new_err(text),
        _ => DownloadError::new_err(text),
    }
}

#[pyclass(frozen)]
struct Running(nafru_downspout::Running);

#[pymethods]
impl Running {
    /// Bytes that are here, the size, bytes in a second, connections.
    fn progress(&self) -> (u64, Option<u64>, u64, usize) {
        let progress = self.0.progress();
        (progress.received, progress.size, progress.speed, progress.connections)
    }

    fn stop(&self) {
        self.0.stop();
    }

    /// None when it still runs after so many seconds. Other threads of Python go on meanwhile.
    fn wait(&self, py: Python<'_>, seconds: f64) -> PyResult<Option<PathBuf>> {
        let time = Duration::try_from_secs_f64(seconds).unwrap_or(Duration::ZERO);
        py.detach(|| self.0.wait_timeout(time)).transpose().map_err(explain)
    }
}

#[pyfunction]
#[allow(clippy::too_many_arguments, reason = "the package has them by name")]
fn start(
    url: String,
    file: Option<PathBuf>,
    folder: Option<PathBuf>,
    connections: Option<usize>,
    headers: Vec<(String, String)>,
    sha256: Option<String>,
    limit: u64,
) -> PyResult<Running> {
    let mut download = Download::new(url).limit(limit);
    if let Some(folder) = folder {
        download = download.to_folder(folder);
    }
    if let Some(file) = file {
        download = download.to_file(file);
    }
    if let Some(connections) = connections {
        download = download.connections(connections);
    }
    if let Some(sum) = sha256 {
        download = download.sha256(sum);
    }
    for (name, value) in headers {
        download = download.header(name, value);
    }
    download.start().map(Running).map_err(explain)
}

#[pymodule]
fn _downspout(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    module.add("DownloadError", py.get_type::<DownloadError>())?;
    module.add("Stopped", py.get_type::<Stopped>())?;
    module.add("ChecksumError", py.get_type::<ChecksumError>())?;
    module.add("__version__", env!("CARGO_PKG_VERSION"))?;
    module.add_class::<Running>()?;
    module.add_function(wrap_pyfunction!(start, module)?)
}
