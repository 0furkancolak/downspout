//! How the command line reaches the downloads. Only one program at a time has them: the window, or without one a
//! program in the background that nobody sees. A command leaves a request in the inbox and gets an answer in a file.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    browser,
    engine::{self, Engine, Shown, State, Wish},
    files,
    inbox::{self, Letter},
    platform::{self, StaysAwake},
    runtime, settings,
    usage::{self, Usage},
};

/// The program in the background ends when it has had nothing to do for that long.
const QUIET: Duration = Duration::from_secs(5);

/// Between two looks into the inbox.
const LOOK: Duration = Duration::from_millis(50);

/// A window may be busy with a slow disk. After that something is wrong.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Request {
    Add { wishes: Vec<Wish> },
    List,
    Pause { ids: Vec<u64> },
    Resume { ids: Vec<u64> },
    Restart { ids: Vec<u64> },
    Remove { ids: Vec<u64>, trashes: bool },
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Answer {
    /// Those that were added.
    pub ids: Vec<u64>,
    /// All that there are, the oldest first.
    pub downloads: Vec<Item>,
    /// The hours in the settings hold everything back now.
    pub is_outside_hours: bool,
    /// What the program that has the downloads takes from the computer.
    #[serde(default)]
    pub usage: Option<Usage>,
    pub error: Option<String>,
}

/// One download as the command line shows it. With `--json` these are the names of the fields, so they stay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: u64,
    /// queued, downloading, checking, paused, finished or failed.
    pub state: String,
    pub name: String,
    /// Where it is, or will be when it is finished.
    pub file: Option<PathBuf>,
    pub url: String,
    pub size: Option<u64>,
    pub received: u64,
    pub percent: Option<f64>,
    pub bytes_per_second: u64,
    pub seconds_left: Option<u64>,
    pub connections: usize,
    /// Seconds since 1970, for one that waits for that.
    pub begins: Option<i64>,
    pub error: Option<String>,
}

impl Item {
    fn new(shown: &Shown) -> Self {
        let download = &shown.download;
        let state = match download.state {
            State::Queued => "queued",
            State::Downloading => "downloading",
            State::Checking => "checking",
            State::Paused => "paused",
            State::Finished => "finished",
            State::Failed => "failed",
        };
        Self {
            id: download.id,
            state: state.into(),
            name: download.name.clone(),
            file: download.file(),
            url: download.url.clone(),
            size: download.size,
            received: shown.received,
            percent: shown.progress().map(|part| (f64::from(part) * 1000.).floor() / 10.),
            bytes_per_second: shown.speed,
            seconds_left: shown.seconds_left(),
            connections: shown.connections,
            begins: download.waits_until(),
            error: download.error.clone(),
        }
    }

    /// Nothing more happens to it by itself.
    pub fn is_over(&self) -> bool {
        matches!(self.state.as_str(), "finished" | "failed" | "paused")
    }
}

/// The oldest first, so that the newest stands next to the prompt.
fn items(shown: &[Shown]) -> Vec<Item> {
    shown.iter().rev().map(Item::new).collect()
}

fn folder(data_folder: &Path) -> PathBuf {
    data_folder.join("answers")
}

/// It becomes the name of a file, so it may not lead anywhere else.
fn answer_file(data_folder: &Path, token: &str) -> Option<PathBuf> {
    let is_plain = token.len() < 100 && token.bytes().all(|byte| byte.is_ascii_digit() || byte == b'-');
    (is_plain && !token.is_empty()).then(|| folder(data_folder).join(format!("{token}.json")))
}

/// Does what is asked and leaves the answer. Called by the program that has the downloads.
pub fn respond(engine: &Engine, data_folder: &Path, token: &str, request: Request) {
    let Some(file) = answer_file(data_folder, token) else { return };
    let result = carry_out(engine, request);
    let answer = Answer {
        downloads: items(&engine.shown()),
        is_outside_hours: engine.is_outside_hours(),
        usage: usage::now(),
        error: result.as_ref().err().map(|error| format!("{error:#}")),
        ids: result.unwrap_or_default(),
    };
    clear_old_answers(data_folder);
    // Whoever asked says that no answer came.
    _ = serde_json::to_string(&answer).map(|answer| files::write_passing(&file, &answer));
}

/// Of commands that were ended before they could read them. They have addresses in them.
fn clear_old_answers(data_folder: &Path) {
    for entry in fs::read_dir(folder(data_folder)).into_iter().flatten().flatten() {
        let written = entry.metadata().and_then(|about| about.modified()).ok();
        if written.and_then(|moment| moment.elapsed().ok()).is_some_and(|age| age > LONGEST_WAIT * 2) {
            _ = fs::remove_file(entry.path());
        }
    }
}

fn carry_out(engine: &Engine, request: Request) -> Result<Vec<u64>> {
    let known: Vec<u64> = engine.shown().iter().map(|shown| shown.download.id).collect();
    let check = |ids: &[u64]| match ids.iter().find(|id| !known.contains(id)) {
        Some(id) => bail!("There is no download {id}"),
        None => Ok(()),
    };
    match request {
        Request::List => {}
        Request::Add { wishes } => return wishes.into_iter().map(|wish| engine.add(wish)).collect(),
        Request::Pause { ids } => {
            check(&ids)?;
            engine.pause(&ids);
        }
        Request::Resume { ids } => {
            check(&ids)?;
            engine.resume(&ids);
        }
        Request::Restart { ids } => {
            check(&ids)?;
            ids.iter().for_each(|id| engine.restart(*id));
        }
        Request::Remove { ids, trashes } => {
            check(&ids)?;
            engine.remove(&ids, trashes)?;
        }
    }
    Ok(Vec::new())
}

/// Asks the program that has the downloads, and starts one in the background when there is none.
pub fn ask(data_folder: &Path, request: Request) -> Result<Answer> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let moment = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let token = format!("{moment}-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
    let file = answer_file(data_folder, &token).context("Downspout does not answer")?;
    inbox::send(data_folder, &Letter::Ask { token, request })?;
    let begin = Instant::now();
    let mut looked: Option<Instant> = None;
    loop {
        if let Some(answer) = files::read(&file)? {
            _ = fs::remove_file(&file);
            let answer: Answer = serde_json::from_str(&answer).context("The answer could not be read")?;
            match answer.error {
                Some(error) => bail!(error),
                None => return Ok(answer),
            }
        }
        // Again after a while, because the window may be closed in between.
        if looked.is_none_or(|looked| looked.elapsed() > Duration::from_secs(1)) {
            looked = Some(Instant::now());
            start_if_nobody_has_them(data_folder)?;
        }
        ensure!(begin.elapsed() < LONGEST_WAIT, "Downspout does not answer");
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn start_if_nobody_has_them(data_folder: &Path) -> Result<()> {
    if inbox::lock(data_folder)?.is_some() {
        let mut command = std::process::Command::new(platform::program()?);
        command.arg("background");
        browser::start_alone(command)?;
    }
    Ok(())
}

/// The list, without starting anything: a look at it should not begin downloads.
pub fn list(data_folder: &Path) -> Result<Vec<Item>> {
    match inbox::lock(data_folder)? {
        Some(_lock) => Ok(items(&engine::saved(data_folder)?)),
        None => Ok(ask(data_folder, Request::List)?.downloads),
    }
}

/// What goes on now. None when nobody has the downloads, and asking would only start somebody.
pub fn status(data_folder: &Path) -> Result<Option<Answer>> {
    match inbox::lock(data_folder)? {
        Some(_lock) => Ok(None),
        None => ask(data_folder, Request::List).map(Some),
    }
}

/// Has the downloads until they are done or a window wants them.
pub fn run_in_background(data_folder: &Path) -> Result<()> {
    loop {
        let Some(lock) = inbox::lock(data_folder)? else { return Ok(()) };
        let runtime = runtime::build()?;
        let rules = settings::load(data_folder).rules();
        let engine = Engine::start(data_folder.to_owned(), rules, runtime.handle())?;
        let for_window = attend(&engine, data_folder);
        runtime.handle().block_on(engine.close());
        drop((engine, runtime, lock));
        if !for_window.is_empty() {
            // Not added here: what only this user may know, such as a cookie, would not outlive this program.
            for letter in &for_window {
                inbox::send(data_folder, letter)?;
            }
            return browser::open_window_if_closed(data_folder);
        }
        // One that came at the last moment.
        if !inbox::has_letters(data_folder) {
            return Ok(());
        }
    }
}

/// Gives the letters that are for a window, or none when nothing is left to do.
// It stays on one thread, because Windows ties the wish to stay awake to it.
fn attend(engine: &Engine, data_folder: &Path) -> Vec<Letter> {
    let mut awake = None;
    let mut last_use = Instant::now();
    loop {
        let mut for_window = Vec::new();
        for letter in inbox::take(data_folder) {
            last_use = Instant::now();
            match letter {
                Letter::Ask { token, request } => respond(engine, data_folder, &token, request),
                letter => for_window.push(letter),
            }
        }
        if !for_window.is_empty() {
            return for_window;
        }
        let is_over = |shown: &Shown| {
            matches!(shown.download.state, State::Paused | State::Finished | State::Failed)
                && shown.connections == 0
        };
        if engine.shown().iter().all(is_over) && !engine.is_busy() {
            awake = None;
            if last_use.elapsed() > QUIET {
                return Vec::new();
            }
        } else {
            awake.get_or_insert_with(StaysAwake::new);
            last_use = Instant::now();
        }
        std::thread::sleep(LOOK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_stays_in_its_folder() {
        let folder = Path::new("/data");
        assert_eq!(answer_file(folder, "12-3-0"), Some(PathBuf::from("/data/answers/12-3-0.json")));
        for wrong in ["", "../settings", "a", "1/2", "1.2"] {
            assert_eq!(answer_file(folder, wrong), None, "{wrong}");
        }
    }
}
