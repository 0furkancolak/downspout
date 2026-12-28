//! Files that only this user can read. The list of downloads is personal.

use std::{
    fs,
    io::{ErrorKind, Write as _},
    path::Path,
};

use anyhow::{Context as _, Result};

use crate::platform;

/// None when there is no such file.
pub fn read(file: &Path) -> Result<Option<String>> {
    match fs::read_to_string(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        content => Ok(Some(content.with_context(|| format!("Could not read {}", file.display()))?)),
    }
}

/// Writes a new file and then swaps it in, so a crash halfway keeps the old one.
pub fn write(file: &Path, content: &str) -> Result<()> {
    swap_in(file, content, true)
}

/// For a message that is read and deleted at once. It does not wait for the disk, which can take seconds while large
/// files are written.
pub fn write_passing(file: &Path, content: &str) -> Result<()> {
    swap_in(file, content, false)
}

fn swap_in(file: &Path, content: &str, is_lasting: bool) -> Result<()> {
    let could_not_write = || format!("Could not write {}", file.display());
    if let Some(folder) = file.parent() {
        platform::make_private_folder(folder).with_context(could_not_write)?;
    }
    let mut new_name = file.file_name().unwrap_or_default().to_owned();
    new_name.push(".new");
    let new_file = file.with_file_name(new_name);
    // One left from a crash may have other permissions.
    remove(&new_file)?;
    let mut writer = platform::private_file()
        .write(true)
        .create_new(true)
        .open(&new_file)
        .with_context(could_not_write)?;
    writer.write_all(content.as_bytes()).with_context(could_not_write)?;
    if is_lasting {
        writer.sync_all().with_context(could_not_write)?;
    }
    drop(writer);
    fs::rename(&new_file, file).with_context(could_not_write)
}

/// Fine when there is no such file.
pub fn remove(file: &Path) -> Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("Could not delete {}", file.display()))
        }
        _ => Ok(()),
    }
}
