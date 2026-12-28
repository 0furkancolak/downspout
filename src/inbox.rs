//! How a browser or a second start of the program reaches the window: a small file in a folder that only this user
//! can read. The window looks there, takes the file and deletes it. So no port is open that a web page could reach.

use std::{
    fs::{self, File},
    io::Write as _,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    engine::{Wish, video::Quality},
    files, platform,
    remote::Request,
};

/// Nobody needs more, and the browser is not trusted to be brief.
const LARGEST: u64 = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Letter {
    /// The program was started again, so the window comes to the front.
    Show,
    #[serde(rename_all = "camelCase")]
    Add {
        url: String,
        #[serde(default)]
        page: Option<String>,
        #[serde(default)]
        name: Option<String>,
        /// Set for a video that a page plays in pieces.
        #[serde(default)]
        video: Option<Quality>,
        #[serde(default)]
        cookie: Option<String>,
        #[serde(default)]
        user_agent: Option<String>,
    },
    /// From the command line, which waits for the answer with this name.
    Ask { token: String, request: Request },
}

impl Letter {
    pub fn add(url: String) -> Self {
        Self::Add { url, page: None, name: None, video: None, cookie: None, user_agent: None }
    }

    pub fn into_wish(self) -> Option<Wish> {
        match self {
            Self::Show | Self::Ask { .. } => None,
            Self::Add { url, page, name, video, cookie, user_agent } => {
                let filled = |text: Option<String>| text.filter(|text| !text.is_empty());
                Some(Wish {
                    url,
                    page: filled(page),
                    name: filled(name),
                    video,
                    cookie: filled(cookie),
                    user_agent: filled(user_agent),
                    ..Wish::default()
                })
            }
        }
    }
}

fn folder(data_folder: &Path) -> PathBuf {
    data_folder.join("inbox")
}

pub fn send(data_folder: &Path, letter: &Letter) -> Result<()> {
    let folder = folder(data_folder);
    platform::make_private_folder(&folder).context("Could not make the inbox")?;
    let moment = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    // The number of the program keeps two that write at the same moment apart. The order of names is the order of time.
    let file = folder.join(format!("{moment:030}-{}.json", std::process::id()));
    let content = serde_json::to_string(letter)?;
    ensure!(content.len() as u64 <= LARGEST, "The message is too long");
    files::write_passing(&file, &content)
}

pub fn has_letters(data_folder: &Path) -> bool {
    fs::read_dir(folder(data_folder)).is_ok_and(|mut entries| entries.next().is_some())
}

/// Takes all letters out, the oldest first. One that cannot be read is thrown away.
pub fn take(data_folder: &Path) -> Vec<Letter> {
    let Ok(entries) = fs::read_dir(folder(data_folder)) else { return Vec::new() };
    let files = entries.filter_map(|entry| Some(entry.ok()?.path()));
    // One that is still being written ends with ".new".
    let mut files: Vec<PathBuf> =
        files.filter(|file| file.extension().is_some_and(|ending| ending == "json")).collect();
    files.sort();
    let read = |file: &PathBuf| {
        let is_small = fs::metadata(file).is_ok_and(|about| about.len() <= LARGEST);
        let content = is_small.then(|| fs::read_to_string(file).ok()).flatten();
        // Without that it would come again and again.
        fs::remove_file(file).ok()?;
        serde_json::from_str(&content?).ok()
    };
    files.iter().filter_map(read).collect()
}

/// Held by the program that has the window, for as long as it runs. None when another one has it.
pub fn lock(data_folder: &Path) -> Result<Option<File>> {
    platform::make_private_folder(data_folder)
        .with_context(|| format!("Could not make {}", data_folder.display()))?;
    let mut file = platform::private_file()
        .write(true)
        .create(true)
        .truncate(false)
        .open(data_folder.join("lock"))
        .context("Could not open the lock")?;
    match file.try_lock() {
        Ok(()) => {
            _ = write!(file, "{}", std::process::id());
            Ok(Some(file))
        }
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(error)) => Err(error).context("Could not lock the data folder"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_arrive_once_in_their_order() {
        let folder = std::env::temp_dir().join(format!("downspout-inbox-{}", std::process::id()));
        assert!(take(&folder).is_empty());
        let letters = [Letter::add("https://a.example/1".into()), Letter::Show];
        for letter in &letters {
            send(&folder, letter).unwrap();
        }
        fs::write(folder.join("inbox/0.json"), "no letter").unwrap();
        assert_eq!(take(&folder), letters);
        assert!(take(&folder).is_empty());
        assert_eq!(fs::read_dir(folder.join("inbox")).unwrap().count(), 0);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_one_program_has_the_window() {
        let folder = std::env::temp_dir().join(format!("downspout-lock-{}", std::process::id()));
        let first = lock(&folder).unwrap();
        assert!(first.is_some() && lock(&folder).unwrap().is_none());
        drop(first);
        assert!(lock(&folder).unwrap().is_some());
        fs::remove_dir_all(folder).unwrap();
    }
}
