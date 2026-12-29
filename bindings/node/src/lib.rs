//! The part of the Node.js package in Rust. `index.js` is what people call.

use std::time::Duration;

use nafru_downspout::{Download, Error, Running};
use napi::{Error as NodeError, Result, Status};
use napi_derive::napi;

/// The kind stands before the text, and `index.js` makes the `code` of the error from it.
fn explain(error: Error) -> NodeError {
    let kind = match error {
        Error::Invalid(_) => "ERR_DOWNLOAD_INVALID",
        Error::Stopped => "ERR_DOWNLOAD_STOPPED",
        Error::Checksum { .. } => "ERR_DOWNLOAD_CHECKSUM",
        _ => "ERR_DOWNLOAD_FAILED",
    };
    NodeError::new(Status::GenericFailure, format!("{kind}: {error}"))
}

#[napi(object)]
pub struct Choices {
    pub file: Option<String>,
    pub folder: Option<String>,
    pub connections: Option<u32>,
    pub headers: Vec<Vec<String>>,
    pub sha256: Option<String>,
    pub limit: f64,
}

#[napi(object)]
pub struct Progress {
    pub received: f64,
    pub size: Option<f64>,
    pub speed: f64,
    pub connections: u32,
}

#[napi]
pub struct Work(Running);

#[napi]
impl Work {
    #[napi]
    pub fn progress(&self) -> Progress {
        let progress = self.0.progress();
        Progress {
            received: progress.received as f64,
            size: progress.size.map(|size| size as f64),
            speed: progress.speed as f64,
            connections: progress.connections as u32,
        }
    }

    #[napi]
    pub fn stop(&self) {
        self.0.stop();
    }

    /// Where the file is, or null while it still runs. Never waits.
    #[napi]
    pub fn look(&self) -> Result<Option<String>> {
        let result = self.0.wait_timeout(Duration::ZERO).transpose().map_err(explain)?;
        Ok(result.map(|file| file.to_string_lossy().into_owned()))
    }
}

#[napi]
pub fn start(url: String, choices: Choices) -> Result<Work> {
    let mut download = Download::new(url).limit(choices.limit as u64);
    if let Some(folder) = choices.folder {
        download = download.to_folder(folder);
    }
    if let Some(file) = choices.file {
        download = download.to_file(file);
    }
    if let Some(connections) = choices.connections {
        download = download.connections(connections as usize);
    }
    if let Some(sum) = choices.sha256 {
        download = download.sha256(sum);
    }
    for header in choices.headers {
        let [name, value] = <[String; 2]>::try_from(header)
            .map_err(|_| NodeError::new(Status::InvalidArg, "A header is a name and a value"))?;
        download = download.header(name, value);
    }
    download.start().map(Work).map_err(explain)
}
