//! The list of downloads, and what runs of it. The window only asks and shows.

mod crew;
pub mod limit;
pub mod name;
pub mod transfer;
pub mod video;

use std::{
    collections::VecDeque,
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tokio::{runtime::Handle, sync::watch, task::JoinHandle, time::sleep};
use tokio_util::sync::CancellationToken;

use crate::{files, platform};
use limit::Limiter;
use name::Category;
use transfer::{Failure, Head, Live, Part, Secrets, Source, Story, Stretch, Transfer, whole};
use video::Quality;

const LIST: &str = "downloads.json";

/// How often the speed is measured and the list is saved.
const TICK: Duration = Duration::from_millis(500);

/// A minute of speeds for the chart.
const SPEEDS_KEPT: usize = 120;

/// The shown speed is the mean of the last three seconds, so that it can be read.
const SPEEDS_AVERAGED: usize = 6;

/// How often a running download notes on the disk how far it is.
const CHECKPOINT: Duration = Duration::from_secs(5);

/// Before a note the disk has to write everything that waits in memory, and all connections wait for that. With this
/// much it takes a moment.
const LITTLE_TO_WRITE: u64 = 64_000_000;

/// More than that waits until here. Every five seconds, it made a download of 4 GB on Windows take three times as long.
const LATEST_CHECKPOINT: Duration = Duration::from_secs(60);

/// Left alone on the disk, because systems get into trouble without any room.
const SPARE: u64 = 100_000_000;

/// For a server that does not answer at all, before the download counts as failed.
const FIRST_TRIES: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Queued,
    Downloading,
    /// Everything is here, and its checksum is being compared.
    Checking,
    Paused,
    Finished,
    Failed,
}

/// One download as it is saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Download {
    pub id: u64,
    pub url: String,
    /// The page the link was on. Some servers want to know it.
    #[serde(default)]
    pub page: Option<String>,
    pub name: String,
    /// The server may not change a name the person typed.
    #[serde(default)]
    pub is_name_chosen: bool,
    /// None follows the settings until the download begins.
    pub folder: Option<PathBuf>,
    pub size: Option<u64>,
    /// None until the server said something.
    #[serde(default)]
    pub is_resumable: Option<bool>,
    /// The server said it can send parts and then did not.
    #[serde(default)]
    pub refuses_parts: bool,
    #[serde(default)]
    pub validator: Option<String>,
    #[serde(default)]
    pub parts: Vec<Part>,
    pub state: State,
    /// Seconds since 1970: a queued one waits until then.
    #[serde(default)]
    pub begins: Option<i64>,
    /// Set for a video that a page plays, with the quality that was chosen.
    #[serde(default)]
    pub video: Option<Quality>,
    /// None follows the settings.
    #[serde(default)]
    pub connections: Option<usize>,
    /// In lowercase hexadecimal.
    #[serde(default)]
    pub sha256: Option<String>,
    /// Seconds since 1970.
    pub added: i64,
    #[serde(default)]
    pub finished: Option<i64>,
    /// How long it has been loading, without the pauses.
    #[serde(default)]
    pub milliseconds: u64,
    /// The highest speed that was shown.
    #[serde(default)]
    pub peak: u64,
    #[serde(default)]
    pub error: Option<String>,
}

impl Download {
    pub fn category(&self) -> Category {
        match self.video {
            Some(Quality::Audio) => Category::Music,
            Some(_) => Category::Video,
            None => Category::of(&self.name),
        }
    }

    /// Where the file is or will be. None before the download began.
    pub fn file(&self) -> Option<PathBuf> {
        self.folder.as_ref().map(|folder| folder.join(&self.name))
    }

    /// When it begins, for one that waits for that.
    pub fn waits_until(&self) -> Option<i64> {
        self.begins.filter(|begins| self.state == State::Queued && *begins > now())
    }

    fn partial_file(&self) -> Option<PathBuf> {
        self.file().map(|file| name::partial(&file))
    }

    /// What it will still take from the disk. Nothing where all of its place is reserved.
    fn missing(&self) -> u64 {
        let Some(file) = self.partial_file().filter(|_| !self.parts.is_empty()) else { return 0 };
        platform::allocated(&file).map_or(0, |taken| self.size.unwrap_or(0).saturating_sub(taken))
    }

    fn forget_progress(&mut self) {
        (self.milliseconds, self.peak) = (0, 0);
        self.parts.clear();
        self.size = None;
        self.is_resumable = None;
        self.validator = None;
        self.error = None;
        self.finished = None;
    }
}

/// What a person or the browser asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wish {
    pub url: String,
    pub page: Option<String>,
    pub name: Option<String>,
    pub folder: Option<PathBuf>,
    pub connections: Option<usize>,
    pub sha256: Option<String>,
    pub video: Option<Quality>,
    /// Only enters the list. Somebody starts it later.
    pub waits: bool,
    /// Seconds since 1970.
    pub begins: Option<i64>,
    pub cookie: Option<String>,
    pub user_agent: Option<String>,
}

/// The part of the settings that downloads follow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rules {
    pub folder: PathBuf,
    pub sorts_into_folders: bool,
    pub running: usize,
    pub connections: Option<usize>,
    /// Bytes in a second. Zero is no limit.
    pub rate: u64,
    /// Minutes since midnight: downloads run from the first until the second.
    pub hours: Option<(u16, u16)>,
}

impl Rules {
    fn folder_for(&self, category: Category) -> PathBuf {
        match self.sorts_into_folders {
            true => self.folder.join(category.label()),
            false => self.folder.clone(),
        }
    }
}

/// One download as the window shows it.
#[derive(Clone, Debug)]
pub struct Shown {
    pub download: Download,
    pub received: u64,
    /// Bytes in a second.
    pub speed: u64,
    pub connections: usize,
    pub stretches: Vec<Stretch>,
    /// How long it has been loading, without the pauses.
    pub time: Duration,
    /// None until it began since the app was opened.
    pub story: Option<Story>,
}

impl Shown {
    pub fn seconds_left(&self) -> Option<u64> {
        let left = self.download.size?.checked_sub(self.received)?;
        (self.speed > 0).then(|| left.div_ceil(self.speed))
    }

    /// From 0 to 1.
    /// Bytes in a second over the whole time.
    pub fn average(&self) -> Option<u64> {
        let time = self.time.as_secs_f64();
        (time > 0. && self.received > 0).then(|| (self.received as f64 / time) as u64)
    }

    pub fn progress(&self) -> Option<f32> {
        match (self.download.state, self.download.size) {
            (State::Finished, _) => Some(1.),
            (_, Some(size)) if size > 0 => Some((self.received as f64 / size as f64).min(1.) as f32),
            _ => None,
        }
    }
}

struct Running {
    cancel: CancellationToken,
    live: Arc<Live>,
    task: Option<JoinHandle<()>>,
    received: u64,
    begun: Instant,
}

struct Entry {
    download: Download,
    secrets: Secrets,
    running: Option<Running>,
    /// Bytes in each tick, the newest last.
    speeds: VecDeque<u64>,
    /// Of the last time it ran.
    story: Option<Story>,
}

impl Entry {
    fn new(download: Download, secrets: Secrets) -> Self {
        Self { download, secrets, running: None, speeds: VecDeque::new(), story: None }
    }

    fn received(&self) -> u64 {
        match (&self.running, self.download.state) {
            (_, State::Finished) => self.download.size.unwrap_or_default(),
            (Some(running), _) => running.live.received(),
            (None, _) => self.download.parts.iter().map(|part| part.written - part.start).sum(),
        }
    }

    fn speed(&self) -> u64 {
        if self.running.is_none() {
            return 0;
        }
        let last: Vec<u64> = self.speeds.iter().rev().take(SPEEDS_AVERAGED).copied().collect();
        let ticks = last.len().max(1) as u64;
        last.iter().sum::<u64>() * 1000 / (ticks * TICK.as_millis() as u64)
    }

    fn shown(&self) -> Shown {
        Shown {
            received: self.received(),
            speed: self.speed(),
            connections: self.running.as_ref().map_or(0, |running| running.live.connections()),
            stretches: match &self.running {
                Some(running) => running.live.stretches(),
                None => {
                    let parts = self.download.parts.iter();
                    let still = |part: &Part| Stretch {
                        start: part.start,
                        next: part.written,
                        end: part.end,
                        is_active: false,
                        speed: 0,
                    };
                    parts.map(still).collect()
                }
            },
            time: Duration::from_millis(self.download.milliseconds)
                + self.running.as_ref().map_or(Duration::ZERO, |running| running.begun.elapsed()),
            story: self.running.as_ref().map(|running| running.live.story()).or_else(|| self.story.clone()),
            download: self.download.clone(),
        }
    }

    /// Asks the transfer to end. It saves what it has and then says so.
    fn stop(&mut self, state: State) {
        self.download.state = state;
        if let Some(running) = &self.running {
            running.cancel.cancel();
        }
    }
}

struct List {
    entries: Vec<Entry>,
    rules: Rules,
    next_id: u64,
    has_unsaved: bool,
    /// Set when the app ends, so that nothing begins again.
    is_closing: bool,
    /// Why the list could not be read or saved.
    problem: Option<String>,
}

impl List {
    /// What the other downloads have not taken from the disk yet belongs to them all the same.
    fn check_room(&self, id: u64, folder: &Path, needed: u64) -> Result<()> {
        // A disk that does not say how much is free may still have room.
        let Ok(free) = platform::free_space(folder) else { return Ok(()) };
        let others = self.entries.iter().map(|entry| &entry.download).filter(|other| {
            let is_here = |other: &PathBuf| platform::is_same_disk(other, folder);
            other.id != id && other.state != State::Finished && other.folder.as_ref().is_some_and(is_here)
        });
        let promised: u64 = others.map(Download::missing).sum();
        let left = free.saturating_sub(promised).saturating_sub(SPARE);
        let (size, left_text) = (crate::format::bytes(needed), crate::format::bytes(left));
        anyhow::ensure!(needed <= left, "The file needs {size}, and the disk has {left_text} left");
        Ok(())
    }

    fn entry(&mut self, id: u64) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|entry| entry.download.id == id)
    }
}

struct Inner {
    data_folder: PathBuf,
    client: Client,
    limiter: Arc<Limiter>,
    list: Mutex<List>,
    saving: Mutex<()>,
    changed: watch::Sender<()>,
    runtime: Handle,
}

/// Cheap to clone. All clones are the same engine.
#[derive(Clone)]
pub struct Engine(Arc<Inner>);

impl Engine {
    /// Reads the list and goes on with what ran when the app ended.
    pub fn start(data_folder: PathBuf, rules: Rules, runtime: Handle) -> Result<Self> {
        let (downloads, problem) = match load(&data_folder) {
            Ok(downloads) => (downloads, None),
            Err(error) => (Vec::new(), Some(format!("{error:#}"))),
        };
        let next_id = downloads.iter().map(|download| download.id + 1).max().unwrap_or(1);
        let entries = downloads.into_iter().map(|mut download| {
            if matches!(download.state, State::Downloading | State::Checking) {
                download.state = State::Queued;
            }
            Entry::new(download, Secrets::default())
        });
        let list = List {
            entries: entries.collect(),
            next_id,
            has_unsaved: false,
            is_closing: false,
            problem,
            rules: rules.clone(),
        };
        let engine = Self(Arc::new(Inner {
            data_folder,
            client: transfer::client()?,
            limiter: Arc::new(Limiter::new(rules.rate)),
            list: Mutex::new(list),
            saving: Mutex::new(()),
            changed: watch::Sender::new(()),
            runtime,
        }));
        engine.schedule();
        engine.0.runtime.spawn(tick(Arc::downgrade(&engine.0)));
        Ok(engine)
    }

    fn list(&self) -> MutexGuard<'_, List> {
        self.0.list.lock().unwrap()
    }

    /// Changes the list, begins what may begin now, and tells the window.
    fn change<T>(&self, change: impl FnOnce(&mut List) -> T) -> T {
        let result = {
            let mut list = self.list();
            list.has_unsaved = true;
            change(&mut list)
        };
        self.schedule();
        self.0.changed.send_replace(());
        result
    }

    /// Changes whenever something else should be on screen.
    pub fn changes(&self) -> watch::Receiver<()> {
        self.0.changed.subscribe()
    }

    /// The newest first.
    pub fn shown(&self) -> Vec<Shown> {
        let list = self.list();
        list.entries.iter().rev().map(Entry::shown).collect()
    }

    /// Bytes in a second for the last minute, the newest last.
    pub fn speeds(&self, id: u64) -> Vec<u64> {
        let ticks_in_second = 1000 / TICK.as_millis() as u64;
        let mut list = self.list();
        list.entry(id)
            .map(|entry| entry.speeds.iter().map(|bytes| bytes * ticks_in_second).collect())
            .unwrap_or_default()
    }

    pub fn is_busy(&self) -> bool {
        self.list().entries.iter().any(|entry| entry.running.is_some())
    }

    pub fn problem(&self) -> Option<String> {
        self.list().problem.clone()
    }

    /// Whether the hours in the settings hold everything back now.
    pub fn is_outside_hours(&self) -> bool {
        self.list().rules.hours.is_some_and(|hours| !is_within(hours, minute_of_day()))
    }

    pub fn set_rules(&self, rules: Rules) {
        self.0.limiter.set_rate(rules.rate);
        self.change(|list| list.rules = rules);
    }

    /// Adds a download. An address that is still on its way in the list is not loaded twice: its id comes back.
    pub fn add(&self, wish: Wish) -> Result<u64> {
        let mut url = parse_address(&wish.url)?;
        let authorization = take_login(&mut url);
        let sha256 = wish.sha256.as_deref().map(str::trim).filter(|text| !text.is_empty());
        let sha256 = sha256.map(parse_sha256).transpose()?;
        let secrets = Secrets { cookie: wish.cookie, authorization, user_agent: wish.user_agent };
        let given_name = wish.name.filter(|name| !name.trim().is_empty()).map(|name| name::sanitize(&name));
        let id = self.change(|list| {
            let is_same = |entry: &&mut Entry| {
                entry.download.url == url.as_str()
                    && entry.download.video == wish.video
                    && entry.download.state != State::Finished
            };
            if let Some(entry) = list.entries.iter_mut().find(is_same) {
                // The browser may bring a fresh login for one that failed.
                entry.secrets = secrets;
                if entry.download.state != State::Checking && entry.running.is_none() && !wish.waits {
                    entry.download.state = State::Queued;
                    entry.download.begins = wish.begins;
                    entry.download.error = None;
                }
                return entry.download.id;
            }
            let id = list.next_id;
            list.next_id += 1;
            let download = Download {
                id,
                page: wish.page,
                is_name_chosen: given_name.is_some(),
                name: given_name.unwrap_or_else(|| name::from_url(&url)),
                url: url.into(),
                folder: wish.folder,
                size: None,
                is_resumable: None,
                refuses_parts: false,
                validator: None,
                parts: Vec::new(),
                state: if wish.waits { State::Paused } else { State::Queued },
                begins: wish.begins,
                video: wish.video,
                connections: wish.connections,
                sha256,
                added: now(),
                finished: None,
                milliseconds: 0,
                peak: 0,
                error: None,
            };
            list.entries.push(Entry::new(download, secrets));
            id
        });
        Ok(id)
    }

    pub fn pause(&self, ids: &[u64]) {
        self.change(|list| {
            for id in ids {
                if let Some(entry) = list.entry(*id)
                    && matches!(entry.download.state, State::Queued | State::Downloading)
                {
                    entry.stop(State::Paused);
                    entry.download.begins = None;
                }
            }
        });
    }

    /// Also begins one now that waits for its time.
    pub fn resume(&self, ids: &[u64]) {
        self.change(|list| {
            for id in ids {
                if let Some(entry) = list.entry(*id)
                    && matches!(entry.download.state, State::Paused | State::Failed | State::Queued)
                {
                    entry.download.state = State::Queued;
                    entry.download.begins = None;
                    entry.download.error = None;
                }
            }
        });
    }

    /// Holds downloads back until then. One that runs stops and goes on at that time.
    pub fn begin_at(&self, ids: &[u64], begins: i64) {
        self.change(|list| {
            for id in ids {
                if let Some(entry) = list.entry(*id)
                    && !matches!(entry.download.state, State::Checking | State::Finished)
                {
                    entry.stop(State::Queued);
                    entry.download.begins = Some(begins);
                    entry.download.error = None;
                }
            }
        });
    }

    /// Loads the file again from its first byte. A finished one keeps its file, and the new one gets another name.
    pub fn restart(&self, id: u64) {
        let unfinished = self.change(|list| {
            let entry = list.entry(id).filter(|entry| entry.running.is_none())?;
            let file = entry.download.partial_file().filter(|_| entry.download.state != State::Finished);
            entry.download.forget_progress();
            entry.download.refuses_parts = false;
            // Not queued yet, so that nothing writes to the file that is deleted next.
            entry.download.state = State::Paused;
            file
        });
        if let Some(file) = unfinished {
            delete_partial(&file);
        }
        self.resume(&[id]);
    }

    /// Takes downloads off the list. What is unfinished is deleted. A finished file stays, or goes to the trash.
    pub fn remove(&self, ids: &[u64], moves_files_to_trash: bool) -> Result<()> {
        let mut finished = Vec::new();
        self.change(|list| {
            for id in ids {
                let Some(place) = list.entries.iter().position(|entry| entry.download.id == *id) else {
                    continue;
                };
                let entry = list.entries.remove(place);
                if entry.download.state == State::Finished {
                    finished.extend(entry.download.file().filter(|file| file.exists()));
                    continue;
                }
                // Without parts it never made a file, and one with that name belongs to something else.
                let has_file = !entry.download.parts.is_empty() || entry.running.is_some();
                let file = entry.download.partial_file().filter(|_| has_file);
                let Some(mut running) = entry.running else {
                    if let Some(file) = &file {
                        delete_partial(file);
                    }
                    continue;
                };
                running.cancel.cancel();
                let task = running.task.take();
                self.0.runtime.spawn(async move {
                    if let Some(task) = task {
                        _ = task.await;
                    }
                    if let Some(file) = &file {
                        delete_partial(file);
                    }
                });
            }
        });
        if moves_files_to_trash && !finished.is_empty() {
            platform::move_to_trash(&finished)?;
        }
        Ok(())
    }

    /// Stops everything and saves it. Downloads that ran go on when the app starts again.
    pub async fn close(&self) {
        let tasks: Vec<JoinHandle<()>> = {
            let mut list = self.list();
            list.is_closing = true;
            let running = list.entries.iter_mut().filter_map(|entry| entry.running.as_mut());
            running
                .filter_map(|running| {
                    running.cancel.cancel();
                    running.task.take()
                })
                .collect()
        };
        for task in tasks {
            // A disk that hangs does not keep the app open for ever.
            _ = tokio::time::timeout(Duration::from_secs(3), task).await;
        }
        self.list().has_unsaved = true;
        self.save();
    }

    fn save(&self) {
        // One at a time, or an older list could be written over a newer one.
        let _turn = self.0.saving.lock().unwrap();
        let content = {
            let mut list = self.list();
            if !std::mem::take(&mut list.has_unsaved) {
                return;
            }
            let downloads: Vec<&Download> = list.entries.iter().map(|entry| &entry.download).collect();
            serde_json::to_string(&downloads)
        };
        let file = self.0.data_folder.join(LIST);
        let saved = content.map_err(Into::into).and_then(|content| files::write(&file, &content));
        if let Err(error) = saved {
            let mut list = self.list();
            // Tried again at the next tick.
            list.has_unsaved = true;
            list.problem = Some(format!("{error:#}"));
        }
    }

    /// Begins queued downloads while there is room, and holds them back outside the hours.
    fn schedule(&self) {
        let mut list = self.list();
        if list.is_closing {
            return;
        }
        if list.rules.hours.is_some_and(|hours| !is_within(hours, minute_of_day())) {
            for entry in &mut list.entries {
                if entry.download.state == State::Downloading {
                    entry.stop(State::Queued);
                }
            }
            return;
        }
        let mut running = list.entries.iter().filter(|entry| entry.running.is_some()).count();
        let limit = list.rules.running;
        for entry in &mut list.entries {
            if running >= limit {
                break;
            }
            let is_held = entry.running.is_some() || entry.download.waits_until().is_some();
            if entry.download.state != State::Queued || is_held {
                continue;
            }
            running += 1;
            entry.download.begins = None;
            entry.download.state = State::Downloading;
            entry.speeds.clear();
            let (cancel, live) = (CancellationToken::new(), Arc::new(Live::default()));
            live.set(&entry.download.parts);
            let work = self.clone().work(entry.download.id, cancel.clone(), Arc::clone(&live));
            let received = live.received();
            let task = Some(self.0.runtime.spawn(work));
            entry.running = Some(Running { cancel, live, task, received, begun: Instant::now() });
        }
    }

    async fn work(self, id: u64, cancel: CancellationToken, live: Arc<Live>) {
        let is_video = self.list().entry(id).is_some_and(|entry| entry.download.video.is_some());
        let result = match is_video {
            true => self.load_video(id, &cancel, &live).await,
            false => match self.load(id, &cancel, &live).await {
                Ok(()) => self.complete(id).await,
                Err(failure) => Err(failure),
            },
        };
        self.change(|list| {
            let Some(entry) = list.entry(id) else { return };
            let running = entry.running.take();
            let download = &mut entry.download;
            if let Some(running) = running {
                download.milliseconds += running.begun.elapsed().as_millis() as u64;
                entry.story = Some(running.live.story());
            }
            if result.is_ok() {
                download.state = State::Finished;
                download.finished = Some(now());
                download.parts.clear();
                download.error = None;
                entry.secrets = Secrets::default();
                return;
            }
            download.parts = match download.is_resumable {
                Some(true) => live.saved(),
                // The next try starts at the first byte again.
                _ => Vec::new(),
            };
            match result {
                // Whoever stopped it has set the state. When the app closes nobody did, so it stays as running.
                Ok(()) | Err(Failure::Stopped) => {}
                Err(failure) => {
                    download.state = State::Failed;
                    download.error = Some(failure.text());
                }
            }
        });
        // At once, because the file has its name now, and a list that does not know that would load it again.
        let saved = tokio::task::spawn_blocking(move || self.save());
        _ = saved.await;
    }

    /// The unfinished one is a folder here, because a video comes in several files that are joined at the end.
    async fn load_video(&self, id: u64, cancel: &CancellationToken, live: &Arc<Live>) -> Result<(), Failure> {
        let gone = || Failure::Final("The download is not in the list any more".into());
        let fail = |error: anyhow::Error| Failure::Final(format!("{error:#}"));
        let (download, secrets, usual) = {
            let mut list = self.list();
            let usual = list.rules.connections;
            let entry = list.entry(id).ok_or_else(gone)?;
            (entry.download.clone(), entry.secrets.clone(), usual)
        };
        let url = Url::parse(&download.url).map_err(|error| Failure::Final(error.to_string()))?;
        live.set(&download.parts);
        let job = video::Job {
            client: &self.0.client,
            limiter: &self.0.limiter,
            url: &url,
            page: download.page.clone(),
            secrets,
            quality: download.video.ok_or_else(gone)?,
            connections: download.connections.or(usual),
            cancel,
        };
        let found = job.find().await?;
        let has_folder =
            !download.parts.is_empty() && download.partial_file().is_some_and(|file| file.is_dir());
        let partial = match has_folder {
            true => download.partial_file().ok_or_else(gone)?,
            false => self.prepare_video(id, &found).map_err(fail)?,
        };
        live.show_progress(live.received(), found.size);
        self.0.changed.send_replace(());
        let file = job.load(&found, &partial, live).await?;

        let mut list = self.list();
        let download = &mut list.entry(id).ok_or_else(gone)?.download;
        let folder = download.folder.clone().ok_or_else(gone)?;
        let wanted = video::name_for(&download.name, &file);
        let is_taken = |path: &Path| name::exists(path) || name::exists(&name::partial(path));
        let name = name::free_name(&folder, &wanted, is_taken);
        platform::mark_as_downloaded(&file);
        let renamed = fs::rename(&file, folder.join(&name));
        renamed.map_err(|error| Failure::Final(format!("Could not give the file its name: {error}")))?;
        delete_partial(&partial);
        download.size = fs::metadata(folder.join(&name)).ok().map(|about| about.len());
        download.name = name;
        Ok(())
    }

    fn prepare_video(&self, id: u64, found: &video::Found) -> Result<PathBuf> {
        let mut list = self.list();
        let rules = list.rules.clone();
        let download = &list.entry(id).context("The download is not in the list any more")?.download;
        let folder = download.folder.clone().unwrap_or_else(|| rules.folder_for(download.category()));
        let wanted = match download.is_name_chosen {
            true => download.name.clone(),
            false => name::sanitize(&found.title),
        };
        fs::create_dir_all(&folder)
            .with_context(|| format!("Could not make the folder {}", folder.display()))?;
        // Picture and sound are there twice while they are joined.
        list.check_room(id, &folder, found.size.unwrap_or(0) * 2)?;
        let is_taken = |path: &Path| name::exists(path) || name::exists(&name::partial(path));
        let name = name::free_name(&folder, &wanted, is_taken);
        let partial = name::partial(&folder.join(&name));
        fs::create_dir(&partial).with_context(|| format!("Could not make {}", partial.display()))?;
        let download = &mut list.entry(id).context("The download is not in the list any more")?.download;
        (download.name, download.folder, download.size) = (name, Some(folder), found.size);
        download.is_resumable = Some(true);
        download.parts = vec![whole(found.size)];
        list.has_unsaved = true;
        Ok(partial)
    }

    async fn load(&self, id: u64, cancel: &CancellationToken, live: &Arc<Live>) -> Result<(), Failure> {
        let mut tries = 0;
        loop {
            let failure = match self.try_load(id, cancel, live).await {
                Ok(()) => return Ok(()),
                Err(failure) => failure,
            };
            let is_resumable =
                self.list().entry(id).is_some_and(|entry| entry.download.is_resumable == Some(true));
            let wait = match &failure {
                Failure::NoRanges => {
                    let mut list = self.list();
                    if let Some(entry) = list.entry(id) {
                        entry.download.refuses_parts = true;
                    }
                    Duration::ZERO
                }
                // A resumable one was tried often enough inside.
                Failure::Passing(_, wait) if !is_resumable && tries + 1 < FIRST_TRIES => {
                    wait.unwrap_or(Duration::from_secs(1 << tries)).min(Duration::from_secs(60))
                }
                _ => return Err(failure),
            };
            tries += 1;
            if tries >= FIRST_TRIES {
                return Err(failure);
            }
            // Its file is made anew.
            self.forget_file(id);
            tokio::select! {
                () = cancel.cancelled() => return Err(Failure::Stopped),
                () = sleep(wait) => {}
            }
        }
    }

    fn forget_file(&self, id: u64) {
        let mut list = self.list();
        let Some(entry) = list.entry(id) else { return };
        if !entry.download.parts.is_empty()
            && let Some(file) = entry.download.partial_file()
        {
            delete_partial(&file);
        }
        entry.download.forget_progress();
    }

    async fn try_load(&self, id: u64, cancel: &CancellationToken, live: &Arc<Live>) -> Result<(), Failure> {
        let gone = || Failure::Final("The download is not in the list any more".into());
        let (download, secrets, connections) = {
            let mut list = self.list();
            let usual = list.rules.connections;
            let entry = list.entry(id).ok_or_else(gone)?;
            let connections = entry.download.connections.or(usual);
            (entry.download.clone(), entry.secrets.clone(), connections)
        };
        let url = Url::parse(&download.url).map_err(|error| Failure::Final(error.to_string()))?;
        let source = Source { url, page: download.page.clone(), secrets };

        let (file, first, is_new) = match open_partial(&download) {
            Some(file) => {
                live.set(&download.parts);
                (file, None, false)
            }
            None => {
                self.forget_file(id);
                let begin = Instant::now();
                let (mut head, response) = tokio::select! {
                    () = cancel.cancelled() => return Err(Failure::Stopped),
                    opened = source.open(&self.0.client, !download.refuses_parts) => opened?,
                };
                let greeting = begin.elapsed();
                head.is_resumable &= !download.refuses_parts;
                let file = self.prepare(id, &head).map_err(|error| Failure::Final(format!("{error:#}")))?;
                live.set(&[whole(head.size)]);
                live.greeted(greeting);
                live.note_answer(&response);
                self.0.changed.send_replace(());
                (file, Some(response), true)
            }
        };
        let (size, validator, is_resumable) = {
            let mut list = self.list();
            let download = &list.entry(id).ok_or_else(gone)?.download;
            (download.size, download.validator.clone(), download.is_resumable == Some(true))
        };
        let file = Arc::new(file);
        self.reserve(id, &file, size, is_new).await?;
        let transfer = Transfer {
            client: self.0.client.clone(),
            source,
            file: Arc::clone(&file),
            live: Arc::clone(live),
            limiter: Arc::clone(&self.0.limiter),
            cancel: cancel.child_token(),
            size,
            validator,
            is_resumable,
            connections,
            direct: std::sync::Mutex::default(),
        };
        // Beside the transfer, because a disk can take seconds to say that everything is written.
        let notes = async {
            let mut last = (Instant::now(), live.received());
            loop {
                sleep(CHECKPOINT).await;
                let is_little = live.received().saturating_sub(last.1) <= LITTLE_TO_WRITE;
                if is_resumable && (is_little || last.0.elapsed() >= LATEST_CHECKPOINT) {
                    last.1 = live.received();
                    self.note_progress(id, &file, live).await;
                    last.0 = Instant::now();
                }
            }
        };
        let result = tokio::select! {
            result = transfer.run(first) => result,
            () = notes => unreachable!("it never ends"),
        };
        result?;
        if size.is_none() {
            let mut list = self.list();
            list.entry(id).ok_or_else(gone)?.download.size = Some(live.received());
        }
        // The system writes the rest from its memory in the next seconds. Waiting for that made a download on Windows
        // take almost twice as long. Browsers do not wait either.
        Ok(())
    }

    /// Chooses the name, and makes the file with its full size, so that every connection can write at its place.
    fn prepare(&self, id: u64, head: &Head) -> Result<fs::File> {
        let mut list = self.list();
        let rules = list.rules.clone();
        let download = &mut list.entry(id).context("The download is not in the list any more")?.download;
        let wanted = if download.is_name_chosen { download.name.clone() } else { head.name.clone() };
        let folder = download.folder.clone().unwrap_or_else(|| rules.folder_for(Category::of(&wanted)));
        fs::create_dir_all(&folder)
            .with_context(|| format!("Could not make the folder {}", folder.display()))?;
        list.check_room(id, &folder, head.size.unwrap_or(0))?;
        let download = &mut list.entry(id).context("The download is not in the list any more")?.download;
        let is_taken = |path: &Path| name::exists(path) || name::exists(&name::partial(path));
        let name = name::free_name(&folder, &wanted, is_taken);
        let partial = name::partial(&folder.join(&name));
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&partial)
            .with_context(|| format!("Could not make {}", partial.display()))?;
        download.folder = Some(folder);
        download.name = name;
        download.size = head.size;
        download.is_resumable = Some(head.is_resumable);
        download.validator = head.validator.clone();
        // Also for one that cannot continue: it says that the file is ours.
        download.parts = vec![whole(head.size)];
        list.has_unsaved = true;
        Ok(file)
    }

    /// Takes the whole place on the disk before the first byte, so that a long download does not find the disk full
    /// at its end. One that goes on may have been begun on a disk or by a version that did not do that.
    async fn reserve(
        &self,
        id: u64,
        file: &Arc<fs::File>,
        size: Option<u64>,
        is_new: bool,
    ) -> Result<(), Failure> {
        let Some(size) = size else { return Ok(()) };
        if !is_new {
            let mut list = self.list();
            let Some(download) = list.entry(id).map(|entry| entry.download.clone()) else { return Ok(()) };
            let folder = download.folder.clone().unwrap_or_default();
            list.check_room(id, &folder, download.missing())
                .map_err(|error| Failure::Final(format!("{error:#}")))?;
            // macOS would reserve it a second time.
            if cfg!(target_os = "macos") {
                return Ok(());
            }
        }
        // Some disks fill the place with zeros, which takes a while.
        let file = Arc::clone(file);
        let reserved = tokio::task::spawn_blocking(move || platform::reserve(&file, size)).await;
        let Err(error) = reserved.map_err(io::Error::other).flatten() else { return Ok(()) };
        if is_new {
            self.forget_file(id);
        }
        Err(Failure::Final(format!("Could not make room for the file: {error}")))
    }

    /// The bytes first and then the note about them, so that after a power cut the note never promises too much.
    async fn note_progress(&self, id: u64, file: &Arc<fs::File>, live: &Live) {
        let parts = live.saved();
        let file = Arc::clone(file);
        if !matches!(tokio::task::spawn_blocking(move || file.sync_data()).await, Ok(Ok(()))) {
            return;
        }
        let mut list = self.list();
        if let Some(entry) = list.entry(id) {
            entry.download.parts = parts;
            list.has_unsaved = true;
        }
    }

    /// Compares the checksum, and gives the file its name.
    async fn complete(&self, id: u64) -> Result<(), Failure> {
        let gone = || Failure::Final("The download is not in the list any more".into());
        let download = self.list().entry(id).ok_or_else(gone)?.download.clone();
        let partial = download.partial_file().ok_or_else(gone)?;
        if let Some(expected) = download.sha256.clone() {
            self.change(|list| {
                if let Some(entry) = list.entry(id) {
                    entry.download.state = State::Checking;
                }
            });
            let checked = partial.clone();
            let found = tokio::task::spawn_blocking(move || sha256(&checked)).await;
            let found = found.map_err(anyhow::Error::from).flatten();
            let found =
                found.map_err(|error| Failure::Final(format!("Could not check the file: {error:#}")))?;
            if found != expected {
                return Err(Failure::Final(format!(
                    "The file is not the expected one. Its SHA-256 is {found}. Start again from the beginning."
                )));
            }
        }
        // Held until the file has its name, so that no other download takes it.
        let mut list = self.list();
        let entry = list.entry(id).ok_or_else(gone)?;
        let folder = entry.download.folder.clone().ok_or_else(gone)?;
        let is_taken = |path: &Path| {
            let other = name::partial(path);
            name::exists(path) || other != partial && name::exists(&other)
        };
        let name = name::free_name(&folder, &download.name, is_taken);
        let file = folder.join(&name);
        platform::mark_as_downloaded(&partial);
        fs::rename(&partial, &file)
            .map_err(|error| Failure::Final(format!("Could not give the file its name: {error}")))?;
        entry.download.name = name;
        Ok(())
    }
}

/// Measures the speeds, saves the list and looks at the clock, until the engine is gone.
async fn tick(engine: std::sync::Weak<Inner>) {
    loop {
        sleep(TICK).await;
        let Some(engine) = engine.upgrade().map(Engine) else { return };
        let is_busy = {
            let mut list = engine.list();
            for entry in &mut list.entries {
                let Some(running) = &mut entry.running else { continue };
                let received = running.live.received();
                // It falls when a connection gives up what was not written yet.
                let new = received.saturating_sub(running.received);
                running.received = received;
                entry.speeds.push_back(new);
                if entry.speeds.len() > SPEEDS_KEPT {
                    entry.speeds.pop_front();
                }
                entry.download.peak = entry.download.peak.max(entry.speed());
            }
            list.entries.iter().any(|entry| entry.running.is_some())
        };
        engine.schedule();
        if is_busy {
            engine.0.changed.send_replace(());
        }
        _ = tokio::task::spawn_blocking(move || engine.save()).await;
    }
}

fn delete_partial(partial: &Path) {
    // Only this program makes a folder with that name, for a video.
    _ = if partial.is_dir() { fs::remove_dir_all(partial) } else { fs::remove_file(partial) };
}

/// None when there is nothing to go on with, or when the file was moved or changed.
fn open_partial(download: &Download) -> Option<fs::File> {
    if download.is_resumable != Some(true) || download.parts.is_empty() {
        return None;
    }
    let file = fs::OpenOptions::new().write(true).open(download.partial_file()?).ok()?;
    (Some(file.metadata().ok()?.len()) == download.size).then_some(file)
}

fn load(data_folder: &Path) -> Result<Vec<Download>> {
    let file = data_folder.join(LIST);
    let Some(content) = files::read(&file)? else { return Ok(Vec::new()) };
    serde_json::from_str(&content).or_else(|error| {
        // Kept, because the next save would write over it.
        let kept = file.with_extension("broken.json");
        fs::rename(&file, &kept).context("The list of downloads is damaged and could not be put aside")?;
        bail!("The list of downloads was damaged and is now in {}: {error}", kept.display())
    })
}

/// The list as it was left, when no engine has it. The newest first.
pub fn saved(data_folder: &Path) -> Result<Vec<Shown>> {
    let entries = load(data_folder)?.into_iter().rev().map(|mut download| {
        if matches!(download.state, State::Downloading | State::Checking) {
            download.state = State::Queued;
        }
        Entry::new(download, Secrets::default()).shown()
    });
    Ok(entries.collect())
}

/// An address that somebody typed, with the login in it as a header.
pub fn source(text: &str) -> Result<Source> {
    let mut url = parse_address(text)?;
    let authorization = take_login(&mut url);
    Ok(Source { url, page: None, secrets: Secrets { authorization, ..Secrets::default() } })
}

/// Adds the scheme when somebody leaves it out.
pub fn parse_address(text: &str) -> Result<Url> {
    let text = text.trim();
    let url = match Url::parse(text) {
        Err(url::ParseError::RelativeUrlWithoutBase) if text.contains('.') => {
            Url::parse(&format!("https://{text}"))
        }
        url => url,
    };
    let url = url.context("This is not an address")?;
    match url.scheme() {
        "http" | "https" if url.has_host() => Ok(url),
        scheme => bail!("Downspout loads http and https, not {scheme}"),
    }
}

/// The name and password go out of the address, which is written to the disk, and into a header, which is not.
fn take_login(url: &mut Url) -> Option<String> {
    if url.username().is_empty() && url.password().is_none() {
        return None;
    }
    let decoded = |text: &str| percent_encoding::percent_decode_str(text).decode_utf8_lossy().into_owned();
    let login = format!("{}:{}", decoded(url.username()), decoded(url.password().unwrap_or_default()));
    _ = url.set_username("");
    _ = url.set_password(None);
    Some(format!("Basic {}", base64(login.as_bytes())))
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for group in bytes.chunks(3) {
        let bits = group.iter().fold(0, |bits, byte| bits << 8 | u32::from(*byte)) << (8 * (3 - group.len()));
        for place in 0..4 {
            match place <= group.len() {
                true => text.push(LETTERS[(bits >> (18 - 6 * place) & 63) as usize].into()),
                false => text.push('='),
            }
        }
    }
    text
}

fn parse_sha256(text: &str) -> Result<String> {
    let text = text.to_ascii_lowercase();
    let text = text.strip_prefix("sha256:").unwrap_or(&text);
    if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("A SHA-256 has 64 digits from 0 to 9 and a to f");
    }
    Ok(text.to_owned())
}

pub fn sha256(file: &Path) -> Result<String> {
    let mut file = fs::File::open(file)?;
    let (mut hasher, mut buffer) = (Sha256::new(), vec![0; 1024 * 1024]);
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            count => hasher.update(&buffer[..count]),
        }
    }
    Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn minute_of_day() -> u16 {
    let time = jiff::Zoned::now().time();
    (i32::from(time.hour()) * 60 + i32::from(time.minute())) as u16
}

/// When the clock shows this minute of the day the next time, in seconds since 1970.
pub fn next_time(minute: u16) -> i64 {
    next_time_after(&jiff::Zoned::now(), minute)
}

fn next_time_after(now: &jiff::Zoned, minute: u16) -> i64 {
    let time = jiff::civil::time((minute / 60 % 24) as i8, (minute % 60) as i8, 0, 0);
    let on = |date: jiff::civil::Date| date.to_datetime(time).to_zoned(now.time_zone().clone());
    let today = on(now.date()).ok().filter(|moment| moment > now);
    let next = today.or_else(|| on(now.date().tomorrow().ok()?).ok());
    next.map_or(now.timestamp().as_second(), |moment| moment.timestamp().as_second())
}

/// From 23:00 until 07:00 goes over midnight.
fn is_within((from, until): (u16, u16), minute: u16) -> bool {
    if from <= until { (from..until).contains(&minute) } else { minute >= from || minute < until }
}

/// Every address in a text, and the ones that a range such as `[01-12]` stands for.
pub fn addresses(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        for address in expand(word) {
            if parse_address(&address).is_ok() && !found.contains(&address) {
                found.push(address);
            }
        }
    }
    found
}

/// At most this many from one range, because a typing mistake should not fill the list.
const LONGEST_RANGE: usize = 1000;

fn expand(address: &str) -> Vec<String> {
    let range = || {
        let (before, rest) = address.split_once('[')?;
        let (range, after) = rest.split_once(']')?;
        let (first, last) = range.split_once('-')?;
        let numbers: (usize, usize) = (first.parse().ok()?, last.parse().ok()?);
        // The host of an IPv6 address has brackets too, but no minus.
        let count = numbers.1.checked_sub(numbers.0)?;
        (count < LONGEST_RANGE).then_some((before, numbers, first.len(), after))
    };
    match range() {
        Some((before, (first, last), width, after)) => {
            (first..=last).map(|number| format!("{before}{number:0width$}{after}")).collect()
        }
        None => vec![address.to_owned()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_can_go_over_midnight() {
        let night = (23 * 60, 7 * 60);
        assert!(is_within(night, 23 * 60) && is_within(night, 0) && is_within(night, 419));
        assert!(!is_within(night, 420) && !is_within(night, 12 * 60));
        assert!(is_within((60, 120), 60) && !is_within((60, 120), 120));
    }

    #[test]
    fn a_time_that_is_over_today_is_meant_for_tomorrow() {
        let now: jiff::Zoned = "2026-03-01T22:30[Europe/Istanbul]".parse().unwrap();
        let at = |minute| next_time_after(&now, minute) - now.timestamp().as_second();
        assert_eq!(at(23 * 60), 30 * 60);
        assert_eq!(at(2 * 60), 210 * 60);
        assert_eq!(at(22 * 60 + 30), 24 * 60 * 60);
    }

    #[test]
    fn a_login_leaves_the_address() {
        let mut url = Url::parse("https://me:p%40ss@a.example/x").unwrap();
        // "me:p@ss"
        assert_eq!(take_login(&mut url).as_deref(), Some("Basic bWU6cEBzcw=="));
        assert_eq!(url.as_str(), "https://a.example/x");
        assert_eq!(take_login(&mut url), None);
        assert_eq!([base64(b""), base64(b"f"), base64(b"fo"), base64(b"foo")], ["", "Zg==", "Zm8=", "Zm9v"]);
    }

    #[test]
    fn only_web_addresses_are_taken() {
        assert_eq!(parse_address(" a.example/b.zip ").unwrap().as_str(), "https://a.example/b.zip");
        for wrong in ["", "hello", "file:///etc/passwd", "ftp://a.example/b", "javascript:alert(1)"] {
            assert!(parse_address(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_text_gives_its_addresses_once() {
        let text = "see https://a.example/x[08-10].zip\nand https://a.example/x09.zip, hello";
        let found = addresses(text);
        assert_eq!(found[..3], [8, 9, 10].map(|number| format!("https://a.example/x{number:02}.zip")));
        assert_eq!(expand("http://[::1]/a"), ["http://[::1]/a"]);
        assert_eq!(expand("a[1-99999]").len(), 1);
        assert_eq!(expand("a[9-1]").len(), 1);
    }
}
