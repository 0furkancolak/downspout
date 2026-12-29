#![doc = include_str!("../README.md")]

mod download;

// What the app of Downspout builds on. It changes whenever the app needs it to.
#[doc(hidden)]
pub mod crew;
#[doc(hidden)]
pub mod disk;
#[doc(hidden)]
pub mod limit;
#[doc(hidden)]
pub mod name;
#[doc(hidden)]
pub mod transfer;

use std::{fmt::Write as _, fs::File, io, path::Path};

use sha2::{Digest as _, Sha256};

pub use download::{Download, Error, Progress, Running};

/// The SHA-256 of a file, as it is usually written.
pub fn sha256(file: &Path) -> io::Result<String> {
    sha256_of(File::open(file)?)
}

fn sha256_of(mut file: impl io::Read) -> io::Result<String> {
    let (mut hasher, mut buffer) = (Sha256::new(), vec![0; 1024 * 1024]);
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            count => hasher.update(&buffer[..count]),
        }
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        _ = write!(text, "{byte:02x}");
        text
    })
}
