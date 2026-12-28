//! The few things a person can change, in one JSON file.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use gpui_kit::Global;
use serde::{Deserialize, Serialize};

use crate::{
    engine::{Rules, transfer::MOST_CONNECTIONS},
    files, platform,
};

const FILE: &str = "settings.json";
const MINUTES_OF_DAY: u16 = 24 * 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// None is the language of the system.
    pub language: Option<String>,
    /// None is the downloads folder of the system.
    pub folder: Option<PathBuf>,
    /// Video, music and so on each get a folder in it.
    pub sorts_into_folders: bool,
    pub running: usize,
    /// None finds out how many are worth it.
    pub connections: Option<usize>,
    /// Megabytes in a second, times ten, so that "0.5" is a whole number here. Zero is no limit.
    pub tenths_of_megabyte: u64,
    pub keeps_hours: bool,
    /// Minutes since midnight.
    pub from: u16,
    pub until: u16,
    /// The person connected the browsers once, so every start says to them where the program is now.
    pub is_connected: bool,
    /// The panel below the list also has what only few want to know.
    pub shows_more: bool,
}

impl Settings {
    pub const RUNNING: [usize; 6] = [1, 2, 3, 5, 8, 12];
    pub const CONNECTIONS: [Option<usize>; 7] =
        [None, Some(1), Some(2), Some(4), Some(8), Some(16), Some(MOST_CONNECTIONS)];
    pub const LIMITS: [u64; 8] = [0, 2, 5, 10, 20, 50, 100, 250];

    pub fn folder(&self) -> PathBuf {
        self.folder.clone().unwrap_or_else(platform::downloads_folder)
    }

    pub fn rules(&self) -> Rules {
        Rules {
            folder: self.folder(),
            sorts_into_folders: self.sorts_into_folders,
            running: self.running,
            connections: self.connections,
            rate: self.tenths_of_megabyte * 100_000,
            hours: self.keeps_hours.then_some((self.from, self.until)),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: None,
            folder: None,
            sorts_into_folders: false,
            running: 3,
            connections: None,
            tenths_of_megabyte: 0,
            keeps_hours: false,
            from: 60,
            until: 7 * 60,
            is_connected: false,
            shows_more: false,
        }
    }
}

impl Global for Settings {}

/// A file that cannot be read gives the defaults, and stays as it is until something is changed.
pub fn load(data_folder: &Path) -> Settings {
    let read = || -> Result<Settings> {
        let content = files::read(&data_folder.join(FILE))?;
        content.map_or_else(|| Ok(Settings::default()), |content| understand(&content))
    };
    read().unwrap_or_default()
}

pub fn save(data_folder: &Path, settings: &Settings) -> Result<()> {
    files::write(&data_folder.join(FILE), &serde_json::to_string_pretty(settings)?)
}

/// A number that is not offered was typed by hand. It is kept within what servers and the app can stand.
fn understand(content: &str) -> Result<Settings> {
    let mut settings: Settings = serde_json::from_str(content).context("The settings could not be read")?;
    settings.running = settings.running.clamp(1, 32);
    settings.connections = settings.connections.map(|count| count.clamp(1, MOST_CONNECTIONS));
    settings.tenths_of_megabyte = settings.tenths_of_megabyte.min(1_000_000);
    settings.from %= MINUTES_OF_DAY;
    settings.until %= MINUTES_OF_DAY;
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_wild_values_become_usable_ones() {
        let settings =
            understand(r#"{"running": 0, "connections": 900, "from": 1500, "unknown": 1}"#).unwrap();
        assert_eq!((settings.running, settings.connections, settings.from), (1, Some(32), 60));
        assert_eq!(settings.rules().hours, None);
        assert!(understand("{ half").is_err());
    }
}
