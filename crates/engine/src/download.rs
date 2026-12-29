//! One download from the outside: say what, start it, look at it, wait for it.

use std::{
    collections::VecDeque,
    fmt,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Seek as _},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use reqwest::{
    Client, StatusCode, Url,
    header::{ACCEPT_ENCODING, HOST, HeaderMap, HeaderName, HeaderValue, IF_RANGE, RANGE, USER_AGENT},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tokio::{sync::Notify, task::spawn_blocking};
use tokio_util::sync::CancellationToken;

use crate::{
    crew, disk, hex,
    limit::Limiter,
    name, sha256_of,
    transfer::{self, Failure, Head, Live, MOST_CONNECTIONS, Part, Secrets, Source, Transfer, whole},
};

/// For a server that does not answer at all, or one that has to begin anew each time.
const TRIES: u32 = 5;

/// The speed is that of the last three seconds, so that it can be read.
const SPEED_STEP: Duration = Duration::from_millis(250);
const SPEEDS: usize = 13;

/// Why there is no file. The text is for people, and never has the address in it, because that can hold a secret.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// What was asked for makes no sense, such as an address that is none.
    Invalid(String),
    /// Somebody stopped it. The same download goes on from there, when the server allows that.
    Stopped,
    /// The file is not the expected one, and is gone again.
    Checksum { expected: String, found: String },
    /// The server, the line or the disk did not do it.
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(text) | Self::Failed(text) => formatter.write_str(text),
            Self::Stopped => formatter.write_str("The download was stopped"),
            Self::Checksum { expected, found } => {
                write!(formatter, "The file has the SHA-256 {found} and not {expected}")
            }
        }
    }
}

impl std::error::Error for Error {}

/// How far a download is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Progress {
    /// Bytes that are here, with those of an earlier try.
    pub received: u64,
    /// Not every server says it.
    pub size: Option<u64>,
    /// Bytes in a second, over the last three.
    pub speed: u64,
    pub connections: usize,
}

#[derive(Clone, Debug)]
enum Target {
    File(PathBuf),
    Folder(PathBuf),
}

/// What to download, and how.
#[derive(Clone, Debug)]
#[must_use = "it does nothing until it is started"]
pub struct Download {
    url: String,
    target: Target,
    connections: Option<usize>,
    limit: u64,
    sha256: Option<String>,
    headers: Vec<(String, String)>,
}

impl Download {
    /// Into the current folder, with the name that the server gives.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            target: Target::Folder(PathBuf::from(".")),
            connections: None,
            limit: 0,
            sha256: None,
            headers: Vec::new(),
        }
    }

    /// Exactly this file. One that is there already is replaced once the new one is whole.
    pub fn to_file(mut self, file: impl Into<PathBuf>) -> Self {
        self.target = Target::File(file.into());
        self
    }

    /// Into this folder, with the name that the server gives. Nothing there is replaced: a name that is taken gets a
    /// number.
    pub fn to_folder(mut self, folder: impl Into<PathBuf>) -> Self {
        self.target = Target::Folder(folder.into());
        self
    }

    /// From 1 to 32. Without it, as many as make it faster.
    pub fn connections(mut self, connections: usize) -> Self {
        self.connections = Some(connections);
        self
    }

    /// The most bytes in a second.
    pub fn limit(mut self, bytes_per_second: u64) -> Self {
        self.limit = bytes_per_second;
        self
    }

    /// The file has to have this SHA-256, or there is an error and no file.
    pub fn sha256(mut self, sum: impl Into<String>) -> Self {
        self.sha256 = Some(sum.into());
        self
    }

    /// One more line for the server, such as `Authorization`. When the server leads to another one, `Authorization` and
    /// `Cookie` stay behind. Others can follow there, as with curl.
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Begins on threads of its own, so it needs no runtime.
    pub fn start(self) -> Result<Running, Error> {
        let plan = Plan::new(self)?;
        let thread = crew::find().ok_or_else(|| Error::Failed("The system gives no threads".into()))?;
        let shared = Arc::new(Shared::default());
        let running = Running { shared: Arc::clone(&shared) };
        thread.spawn(async move {
            let end = End(shared);
            let result = plan.run(&end.0).await;
            end.0.end(result);
        });
        Ok(running)
    }

    /// Starts it and waits, with any async runtime. When the future is dropped, the download stops.
    pub async fn run(self) -> Result<PathBuf, Error> {
        self.start()?.finished().await
    }

    /// Starts it and waits.
    pub fn run_blocking(self) -> Result<PathBuf, Error> {
        self.start()?.wait()
    }
}

/// A download that was started. It stops when this is dropped.
#[must_use = "the download stops when this is dropped"]
pub struct Running {
    shared: Arc<Shared>,
}

impl Running {
    pub fn progress(&self) -> Progress {
        let live = self.shared.live.lock().unwrap().clone();
        let received = live.received();
        let speeds = self.shared.speeds.lock().unwrap();
        let speed = speeds.front().map_or(0., |(time, before)| {
            received.saturating_sub(*before) as f64 / time.elapsed().as_secs_f64().max(0.001)
        });
        Progress {
            received,
            size: *self.shared.size.lock().unwrap(),
            speed: speed as u64,
            connections: live.connections(),
        }
    }

    /// Returns at once. What is here already stays, so that the same download can go on later.
    pub fn stop(&self) {
        self.shared.cancel.cancel();
    }

    /// Where the file is, once it is whole.
    pub fn wait(&self) -> Result<PathBuf, Error> {
        loop {
            if let Some(result) = self.wait_timeout(Duration::from_secs(3600)) {
                return result;
            }
        }
    }

    /// None when it still runs after this time.
    pub fn wait_timeout(&self, time: Duration) -> Option<Result<PathBuf, Error>> {
        let result = self.shared.result.lock().unwrap();
        let waited = self.shared.ended.wait_timeout_while(result, time, |result| result.is_none());
        waited.unwrap().0.clone()
    }

    /// The same as `wait`, for async code.
    pub async fn finished(&self) -> Result<PathBuf, Error> {
        loop {
            // Before the look, or an end between the two would be missed.
            let notified = self.shared.notify.notified();
            if let Some(result) = self.wait_timeout(Duration::ZERO) {
                return result;
            }
            notified.await;
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What the one who waits and the one who works both see.
#[derive(Default)]
struct Shared {
    cancel: CancellationToken,
    /// A new one for each try.
    live: Mutex<Arc<Live>>,
    size: Mutex<Option<u64>>,
    speeds: Mutex<VecDeque<(Instant, u64)>>,
    result: Mutex<Option<Result<PathBuf, Error>>>,
    ended: Condvar,
    notify: Notify,
}

impl Shared {
    fn end(&self, result: Result<PathBuf, Error>) {
        self.result.lock().unwrap().get_or_insert(result);
        self.ended.notify_all();
        self.notify.notify_waiters();
    }

    async fn measure(&self, live: &Live) {
        self.speeds.lock().unwrap().clear();
        loop {
            {
                let mut speeds = self.speeds.lock().unwrap();
                speeds.push_back((Instant::now(), live.received()));
                if speeds.len() > SPEEDS {
                    speeds.pop_front();
                }
            }
            tokio::time::sleep(SPEED_STEP).await;
        }
    }
}

/// Also when the work panics somebody has to tell those who wait.
struct End(Arc<Shared>);

impl Drop for End {
    fn drop(&mut self) {
        self.0.end(Err(Error::Failed("The download broke off".into())));
    }
}

/// Beside an unfinished file. Tells what is there, and that the file is ours.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Note {
    /// Its hash, because an address can hold a secret. Without the question, which is often new each time.
    address: String,
    size: Option<u64>,
    validator: Option<String>,
    parts: Vec<Part>,
}

impl Note {
    fn place(partial: &Path) -> PathBuf {
        let mut place = partial.as_os_str().to_owned();
        place.push(".json");
        place.into()
    }

    fn read(partial: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(Self::place(partial)).ok()?).ok()
    }

    /// First beside the old one, so that there is always a whole one.
    fn write(&self, partial: &Path) -> io::Result<()> {
        let place = Self::place(partial);
        let new = place.with_extension("json.new");
        fs::write(&new, serde_json::to_vec(self)?)?;
        fs::rename(new, place)
    }

    /// Whether the unfinished file is the beginning of what the server has now.
    fn fits(&self, other: &Self, partial: &Path) -> bool {
        let is_same = self.address == other.address && self.size == other.size;
        // Without a sign of the version nobody knows whether the file is still the same.
        let is_known = self.validator.is_some() && self.validator == other.validator;
        let is_whole = fs::metadata(partial).is_ok_and(|about| Some(about.len()) == self.size);
        is_same && is_known && is_whole && self.is_sound()
    }

    /// The parts lie side by side and fill the file.
    fn is_sound(&self) -> bool {
        let mut parts = self.parts.clone();
        parts.sort_by_key(|part| (part.start, part.end));
        let end = parts.iter().try_fold(0, |end, part| {
            (part.start == end && part.start <= part.written && part.written <= part.end).then_some(part.end)
        });
        end.is_some() && end == self.size
    }
}

/// A `Download` that was checked.
struct Plan {
    source: Source,
    target: Target,
    connections: Option<usize>,
    limiter: Arc<Limiter>,
    sha256: Option<String>,
}

/// Why a try did not bring the file.
enum Problem {
    /// The server did not even begin, or cannot go on, so that a new try has to begin anew.
    Early(Failure),
    Late(Failure),
    Other(Error),
}

impl From<Error> for Problem {
    fn from(error: Error) -> Self {
        Self::Other(error)
    }
}

fn failed(what: &str, place: &Path, error: impl fmt::Display) -> Error {
    Error::Failed(format!("{what} {}: {error}", place.display()))
}

impl Plan {
    fn new(download: Download) -> Result<Self, Error> {
        let invalid = |text: &str| Err(Error::Invalid(text.into()));
        let Ok(mut url) = Url::parse(download.url.trim()) else {
            return invalid("This is not an address");
        };
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            return invalid("Only addresses with http and https can be loaded");
        }
        url.set_fragment(None);
        if download.connections.is_some_and(|count| !(1..=MOST_CONNECTIONS).contains(&count)) {
            return Err(Error::Invalid(format!("From 1 to {MOST_CONNECTIONS} connections are possible")));
        }
        if matches!(&download.target, Target::File(file) if file.file_name().is_none()) {
            return invalid("The file has no name");
        }
        let sha256 = download.sha256.map(|sum| sum.trim().to_ascii_lowercase());
        if sha256.as_ref().is_some_and(|sum| sum.len() != 64 || !sum.bytes().all(|b| b.is_ascii_hexdigit())) {
            return invalid("A SHA-256 has 64 digits from 0 to f");
        }
        let (mut headers, mut secrets) = (HeaderMap::new(), Secrets::default());
        for (name, value) in download.headers {
            let (Ok(key), Ok(content)) = (name.parse::<HeaderName>(), value.parse::<HeaderValue>()) else {
                // Not the value, which can be a secret.
                return Err(Error::Invalid(format!("The header {name:?} cannot be sent")));
            };
            if [RANGE, IF_RANGE, ACCEPT_ENCODING, HOST].contains(&key) {
                return Err(Error::Invalid(format!("The header {name:?} is not free to choose")));
            }
            if key == USER_AGENT {
                secrets.user_agent = Some(value);
            } else {
                headers.append(key, content);
            }
        }
        Ok(Self {
            source: Source { url, page: None, secrets, headers },
            target: download.target,
            connections: download.connections,
            limiter: Arc::new(Limiter::new(download.limit)),
            sha256,
        })
    }

    async fn run(self, shared: &Shared) -> Result<PathBuf, Error> {
        let client = client()?;
        let (mut tries, mut wants_parts) = (0, true);
        loop {
            tries += 1;
            let (failure, is_early) = match self.attempt(&client, shared, wants_parts).await {
                Ok(file) => return Ok(file),
                Err(Problem::Other(error)) => return Err(error),
                Err(Problem::Early(failure)) => (failure, true),
                Err(Problem::Late(failure)) => (failure, false),
            };
            let wait = match &failure {
                Failure::Stopped => return Err(Error::Stopped),
                _ if tries >= TRIES => return Err(Error::Failed(failure.text())),
                Failure::NoRanges if wants_parts => {
                    wants_parts = false;
                    Duration::ZERO
                }
                Failure::Changed => Duration::ZERO,
                // Whatever can go on was tried often enough inside.
                Failure::Passing(_, wait) if is_early => {
                    wait.unwrap_or(Duration::from_secs(1 << (tries - 1))).min(Duration::from_secs(60))
                }
                _ => return Err(Error::Failed(failure.text())),
            };
            tokio::select! {
                () = shared.cancel.cancelled() => return Err(Error::Stopped),
                () = tokio::time::sleep(wait) => {}
            }
        }
    }

    async fn attempt(&self, client: &Client, shared: &Shared, wants_parts: bool) -> Result<PathBuf, Problem> {
        // What is here already does not have to come again only to learn whether the server still has the same file.
        let has_begun = wants_parts
            && matches!(&self.target, Target::File(file) if name::exists(&Note::place(&name::partial(file))));
        let open = async {
            if has_begun {
                let (head, response) = self.source.look(client).await?;
                return Ok((head, response, Vec::new()));
            }
            self.source.open_early(client, wants_parts, self.connections).await
        };
        let begin = Instant::now();
        let (mut head, mut response, early) = tokio::select! {
            () = shared.cancel.cancelled() => return Err(Problem::Early(Failure::Stopped)),
            opened = open => opened.map_err(Problem::Early)?,
        };
        let greeting = begin.elapsed();
        head.is_resumable &= wants_parts;
        let note = self.note(&head);
        let (partial, file, parts) = self.prepare(&note, &head)?;
        let is_new = parts.is_none();
        let file = Arc::new(file);
        let live = Arc::new(Live::default());
        live.set(&parts.unwrap_or_else(|| vec![whole(head.size)]));
        live.greeted(greeting);
        live.note_answer(&response);
        *shared.live.lock().unwrap() = Arc::clone(&live);
        *shared.size.lock().unwrap() = head.size;

        let clean = || {
            _ = fs::remove_file(&partial);
            _ = fs::remove_file(Note::place(&partial));
        };
        if has_begun && is_new && response.status() == StatusCode::PARTIAL_CONTENT {
            // It begins anew, and that was only the first byte.
            let opened = tokio::select! {
                () = shared.cancel.cancelled() => Err(Failure::Stopped),
                opened = self.source.open(client, wants_parts) => opened,
            };
            let is_same = |now: &Head| now.size == head.size && now.validator == head.validator;
            response = match opened {
                Ok((now, response)) if is_same(&now) => response,
                other => {
                    clean();
                    return Err(Problem::Early(other.err().unwrap_or(Failure::Changed)));
                }
            };
        }
        if let Some(size) = head.size.filter(|_| is_new) {
            let folder = partial.parent().unwrap_or(Path::new("."));
            let folder = if folder.as_os_str().is_empty() { Path::new(".") } else { folder };
            if disk::free_space(folder).is_ok_and(|free| free < size) {
                clean();
                let text = format!("The disk has not enough room for {size} bytes");
                return Err(Error::Failed(text).into());
            }
            // Some disks fill the place with zeros, which takes a while.
            let reserved = Arc::clone(&file);
            let reserved = spawn_blocking(move || disk::reserve(&reserved, size)).await;
            if let Err(error) = reserved.map_err(io::Error::other).flatten() {
                clean();
                return Err(failed("Could not make room for", &partial, error).into());
            }
        }
        let transfer = Transfer {
            client: client.clone(),
            source: self.source.clone(),
            file: Arc::clone(&file),
            live: Arc::clone(&live),
            limiter: Arc::clone(&self.limiter),
            cancel: shared.cancel.child_token(),
            size: head.size,
            validator: head.validator.clone(),
            is_resumable: head.is_resumable,
            connections: self.connections,
            direct: Mutex::default(),
        };
        let write_note = |parts| {
            // Without it only a later try has to begin anew.
            _ = Note { parts, ..self.note(&head) }.write(&partial);
        };
        let notes = async {
            match head.is_resumable {
                true => transfer::keep_notes(&file, &live, write_note).await,
                false => std::future::pending().await,
            }
        };
        let result = tokio::select! {
            result = transfer.run(is_new.then_some(response), early) => result,
            () = notes => unreachable!("they never end"),
            () = shared.measure(&live) => unreachable!("it never ends"),
        };
        if let Err(failure) = result {
            let is_useless = matches!(failure, Failure::Changed | Failure::NoRanges);
            if is_useless || !head.is_resumable || head.validator.is_none() {
                clean();
                return Err(Problem::Early(failure));
            }
            let synced = Arc::clone(&file);
            if matches!(spawn_blocking(move || synced.sync_data()).await, Ok(Ok(()))) {
                write_note(live.saved());
            }
            return Err(Problem::Late(failure));
        }
        *shared.size.lock().unwrap() = Some(live.received());
        if let Some(expected) = &self.sha256 {
            // Windows lets nobody else read a locked file, not even this program when it opens the file once more.
            let checked = Arc::clone(&file);
            let check = move || {
                (&*checked).rewind()?;
                sha256_of(&*checked)
            };
            let found = spawn_blocking(check).await.map_err(io::Error::other).flatten();
            let found = found.map_err(|error| failed("Could not read", &partial, error))?;
            if found != *expected {
                clean();
                return Err(Error::Checksum { expected: expected.clone(), found }.into());
            }
        }
        let place = match &self.target {
            Target::File(file) => file.clone(),
            // Somebody may have taken the name meanwhile.
            Target::Folder(folder) => {
                let wanted = partial.with_extension("");
                let wanted = wanted.file_name().unwrap_or_default().to_string_lossy();
                folder.join(name::free_name(folder, &wanted, name::exists))
            }
        };
        // The file is still locked, so nobody takes it for an unfinished one.
        fs::rename(&partial, &place).map_err(|error| failed("Could not make", &place, error))?;
        _ = fs::remove_file(Note::place(&partial));
        // A connection that nobody needs any more may hold the file a little longer, and on Windows nobody could read it.
        _ = file.unlock();
        Ok(place)
    }

    fn note(&self, head: &Head) -> Note {
        let mut address = self.source.url.clone();
        address.set_query(None);
        _ = address.set_password(None);
        Note {
            address: hex(&Sha256::digest(address.as_str())),
            size: head.size,
            validator: head.validator.clone(),
            parts: vec![whole(head.size)],
        }
    }

    /// Where the bytes go until they are all there, with the parts of an earlier try.
    fn prepare(&self, note: &Note, head: &Head) -> Result<(PathBuf, File, Option<Vec<Part>>), Error> {
        let fits = |partial: &Path| {
            head.is_resumable && Note::read(partial).is_some_and(|old| old.fits(note, partial))
        };
        let partial = match &self.target {
            Target::File(file) => name::partial(file),
            Target::Folder(folder) => {
                let is_taken = |file: &Path| {
                    let partial = name::partial(file);
                    name::exists(file) || name::exists(&partial) && !fits(&partial)
                };
                name::partial(&folder.join(name::free_name(folder, &head.name, is_taken)))
            }
        };
        if let Some(folder) = partial.parent().filter(|folder| !folder.as_os_str().is_empty()) {
            fs::create_dir_all(folder).map_err(|error| failed("Could not make the folder", folder, error))?;
        }
        if name::exists(&partial) && !name::exists(&Note::place(&partial)) {
            return Err(failed("Somebody else made", &partial, "it is in the way"));
        }
        let mut options = OpenOptions::new();
        let opened = options.read(true).write(true).create(true).truncate(false).open(&partial);
        let file = opened.map_err(|error| failed("Could not make", &partial, error))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(failed("Could not write", &partial, "another download does that now"));
            }
            // Some disks in a network know no locks.
            Err(TryLockError::Error(_)) => {}
        }
        // The other one may have finished, and taken its name, just before the lock.
        if !name::exists(&partial) {
            return Err(failed("Could not write", &partial, "another download has just finished it"));
        }
        if fits(&partial)
            && let Some(old) = Note::read(&partial)
        {
            return Ok((partial, file, Some(old.parts)));
        }
        let begun = note.write(&partial).and_then(|()| file.set_len(0));
        begun.map_err(|error| failed("Could not write", &partial, error))?;
        Ok((partial, file, None))
    }
}

/// One for all, because making it reads all certificates of the system.
fn client() -> Result<Client, Error> {
    static CLIENT: Mutex<Option<(u32, Client)>> = Mutex::new(None);
    let mut client = CLIENT.lock().unwrap();
    let process = std::process::id();
    if let Some((owner, client)) = &*client
        && *owner == process
    {
        return Ok(client.clone());
    }
    // macOS ends a forked process that asks for its proxy or its certificates.
    if client.is_some() && cfg!(target_os = "macos") {
        let reason = "macOS allows no downloads in a forked process, start it with `spawn`";
        return Err(Error::Failed(reason.into()));
    }
    let made = transfer::client().map_err(|error| Error::Failed(transfer::explain(error)))?;
    // After a fork its open connections still belong to the other process, and to end them here would disturb it.
    std::mem::forget(client.replace((process, made)));
    Ok(client.as_ref().expect("it was just made").1.clone())
}
