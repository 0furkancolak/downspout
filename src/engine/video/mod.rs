//! Videos that a page plays in pieces. There is no single file behind them, so this finds the list of the pieces,
//! loads them, and joins picture and sound into one MP4. Copy protection stays as it is: such videos are refused.

mod fragments;
pub mod helpers;
mod join;
mod manifest;
mod packets;
mod youtube;

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use aes::cipher::{BlockModeDecrypt as _, KeyIvInit as _, block_padding::Pkcs7};
use anyhow::Result;
use reqwest::{Client, header::RANGE};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tokio::{sync::Mutex, task::JoinSet, time::timeout};
use tokio_util::sync::CancellationToken;
use url::Url;

use downspout_engine::{crew, limit::Limiter};

use super::{
    name,
    transfer::{self, Failure, LONGEST_SILENCE, Live, Secrets, Source},
};
use join::Kind;
use manifest::{Key, Manifest, Picture, Piece, Place};

const NOTHING: &str = "No video that Downspout can load was found on this page. Play it in the browser, and look at the extension then.";

/// Lists and pages are texts. Whatever is larger is something else.
const LARGEST_TEXT: usize = 32 << 20;

/// Pieces at the same time, when the settings leave it open. They are small, so most of the time goes by waiting.
const CONNECTIONS: usize = 12;

/// A whole file is loaded in pieces of this size.
const PIECE: u64 = 8 << 20;

/// All connections together keep the pieces they are loading in memory.
const LARGEST_PIECE: usize = 256 << 20;

/// For one piece, each time after a longer wait.
const TRIES: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Quality {
    Best,
    /// No more lines than that.
    Height(u32),
    Audio,
}

/// What a page has to offer, for the person to choose from.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub title: String,
    pub seconds: Option<u64>,
    pub heights: Vec<Height>,
    pub has_audio: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Height {
    pub height: u32,
    /// With the sound. An estimate.
    pub size: Option<u64>,
}

fn is_list(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.ends_with(".m3u8") || path.ends_with(".mpd")
}

fn is_of(url: &Url, known: &str) -> bool {
    let front = url.host_str().and_then(|host| host.strip_suffix(known));
    front.is_some_and(|front| front.is_empty() || front.ends_with('.'))
}

fn is_youtube(url: &Url) -> bool {
    ["youtube.com", "youtu.be"].iter().any(|host| is_of(url, host))
}

/// Addresses where somebody means the video and not the page.
pub fn is_video_page(url: &Url) -> bool {
    const HOSTS: [&str; 5] = ["vimeo.com", "dailymotion.com", "twitch.tv", "streamable.com", "tiktok.com"];
    let is_known = is_youtube(url) || HOSTS.iter().any(|host| is_of(url, host));
    is_known && url.path().len() > 1 || is_list(url.path())
}

/// Lists, pages and pieces, all asked for in the same way.
#[derive(Clone)]
struct Asker {
    client: Client,
    page: Option<String>,
    secrets: Secrets,
    /// Only this one gets the cookies. The pieces often come from somebody else.
    host: Option<String>,
}

impl Asker {
    fn source(&self, url: &Url) -> Source {
        let mut secrets = self.secrets.clone();
        if url.host_str() != self.host.as_deref() || url.scheme() != "https" && self.is_safe() {
            (secrets.cookie, secrets.authorization) = (None, None);
        }
        Source { url: url.clone(), page: self.page.clone(), secrets, headers: Default::default() }
    }

    fn with(mut self, user_agent: &Option<String>) -> Self {
        if user_agent.is_some() {
            self.secrets.user_agent.clone_from(user_agent);
        }
        self
    }

    fn is_safe(&self) -> bool {
        self.page.as_ref().is_some_and(|page| page.starts_with("https:"))
    }

    /// The bytes, and the address where they were in the end.
    async fn bytes(
        &self,
        url: &Url,
        range: Option<(u64, u64)>,
        most: usize,
        arrived: &(dyn Fn(usize) + Sync),
        limiter: Option<&Limiter>,
    ) -> Result<(Vec<u8>, Url), Failure> {
        let mut request = self.source(url).request(&self.client);
        if let Some((first, last)) = range {
            request = request.header(RANGE, format!("bytes={first}-{last}"));
        }
        let mut response = transfer::send(request).await?;
        transfer::check_status(&response)?;
        let is_part = response.status().as_u16() == 206;
        let last_url = response.url().clone();
        let expected = response.content_length();
        let mut bytes = Vec::with_capacity(expected.unwrap_or(0).min(1 << 24) as usize);
        loop {
            let chunk = match timeout(LONGEST_SILENCE, response.chunk()).await {
                Ok(Ok(Some(chunk))) => chunk,
                Ok(Ok(None)) => break,
                Ok(Err(error)) => {
                    let reason = transfer::explain(error);
                    return Err(Failure::Passing(format!("The transfer broke off: {reason}"), None));
                }
                Err(_) => return Err(Failure::Passing("The server does not answer".into(), None)),
            };
            if bytes.len() + chunk.len() > most {
                return Err(Failure::Final("The video is damaged".into()));
            }
            bytes.extend_from_slice(&chunk);
            arrived(chunk.len());
            if let Some(limiter) = limiter {
                limiter.pay(chunk.len()).await;
            }
        }
        if let Some((first, last)) = range {
            // A server without ranges sends everything.
            if !is_part {
                let part = bytes.get(first as usize..=last as usize);
                bytes = part.ok_or_else(|| Failure::Final("The video is damaged".into()))?.to_vec();
            } else if bytes.len() as u64 != last - first + 1 {
                return Err(Failure::Passing("The server sent only a part".into(), None));
            }
        }
        Ok((bytes, last_url))
    }

    async fn text(&self, url: &Url) -> Result<(String, Url), Failure> {
        let mut tries = 0;
        loop {
            match self.bytes(url, None, LARGEST_TEXT, &|_| {}, None).await {
                Ok((bytes, url)) => return Ok((String::from_utf8_lossy(&bytes).into_owned(), url)),
                Err(Failure::Passing(..)) if tries < 2 => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_secs(tries)).await;
                }
                Err(failure) => return Err(failure),
            }
        }
    }

    /// What lies behind an address: a list, a file, or a page that names one of the two.
    async fn look(&self, url: &Url) -> Result<(Manifest, Option<String>), Failure> {
        let fail = |error: anyhow::Error| Failure::Final(format!("{error:#}"));
        if is_youtube(url) {
            return youtube::look(url).await.map_err(fail);
        }
        let (mut url, mut title) = (url.clone(), None);
        // The page, and then what it names.
        for _ in 0..2 {
            let (head, response) = self.source(&url).open(&self.client, true).await?;
            let kind = response.headers().get("content-type");
            let kind = kind.and_then(|kind| kind.to_str().ok()).unwrap_or_default().to_ascii_lowercase();
            let is_text = kind.contains("text") || kind.contains("mpegurl") || kind.contains("xml");
            let is_large = head.size.is_some_and(|size| size > LARGEST_TEXT as u64);
            let last_url = response.url().clone();
            drop(response);
            if is_large || !is_text && !is_list(url.path()) {
                let is_video = kind.starts_with("video/") || kind.starts_with("audio/") || is_large;
                if !is_video {
                    break;
                }
                let picture = Picture { height: None, rate: 0, place: Place::File(last_url), sound: None };
                return Ok((Manifest { pictures: vec![picture], ..Manifest::default() }, title));
            }
            let (text, last_url) = self.text(&url).await?;
            if manifest::is_hls(&text) {
                return Ok((manifest::read_hls(&text, &last_url).map_err(fail)?, title));
            }
            if manifest::is_dash(&text) {
                return Ok((manifest::read_dash(&text, &last_url).map_err(fail)?, title));
            }
            title = title_of(&text);
            let Some(named) = video_in(&text, &last_url) else { break };
            url = named;
        }
        Err(Failure::Final(NOTHING.into()))
    }

    async fn pieces(&self, place: &Place) -> Result<(Vec<Piece>, f64), Failure> {
        let fail = |error: anyhow::Error| Failure::Final(format!("{error:#}"));
        match place {
            Place::Pieces(pieces) => Ok((pieces.clone(), 0.)),
            Place::List(url) => {
                let (text, url) = self.text(url).await?;
                manifest::read_hls_pieces(&text, &url).map_err(fail)
            }
            Place::File(url) => {
                let (head, response) = self.source(url).open(&self.client, true).await?;
                let url = response.url().clone();
                let piece = |range| Piece { url: url.clone(), range, key: None, breaks: false };
                let Some(size) = head.size.filter(|_| head.is_resumable) else {
                    return Ok((vec![piece(None)], 0.));
                };
                let ranges = (0..size).step_by(PIECE as usize);
                let ranges = ranges.map(|first| piece(Some((first, (first + PIECE).min(size) - 1))));
                Ok((ranges.collect(), 0.))
            }
        }
    }
}

/// The first list that a page names, or else the first file. Pages write addresses in many ways, also in their
/// scripts, and all of them stand between quotes.
fn video_in(page: &str, base: &Url) -> Option<Url> {
    let page = page.replace("\\/", "/").replace("\\u002F", "/").replace("\\u0026", "&").replace("&amp;", "&");
    let words = || page.split(['"', '\'', '`', '<', '>', ' ', '\n', '\t', '\\']);
    let find = |endings: &[&str]| {
        words().filter(|word| word.len() < 4000).find_map(|word| {
            // Cheap first, because a page has a hundred thousand words.
            endings.iter().find(|ending| word.contains(**ending))?;
            let url = base.join(word).ok().filter(|url| matches!(url.scheme(), "http" | "https"))?;
            let path = url.path().to_ascii_lowercase();
            let has_name =
                |ending: &&str| path.strip_suffix(*ending).is_some_and(|front| !front.ends_with('/'));
            endings.iter().any(has_name).then_some(url)
        })
    };
    find(&[".m3u8"]).or_else(|| find(&[".mpd"])).or_else(|| find(&[".mp4", ".webm", ".m4v"]))
}

fn title_of(page: &str) -> Option<String> {
    let start = page.find("<title")?;
    let title = page[start..].split_once('>')?.1.split_once("</")?.0;
    let title = [("&amp;", "&"), ("&quot;", "\""), ("&#39;", "'"), ("&lt;", "<"), ("&gt;", ">")]
        .iter()
        .fold(title.to_owned(), |title, (code, character)| title.replace(code, character));
    Some(title.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|title| !title.is_empty())
}

/// The name of the file without its ending.
fn title_from(url: &Url) -> String {
    let name = name::from_url(url);
    name.rsplit_once('.').map_or(name.clone(), |(front, _)| front.to_owned())
}

fn host_of(url: &Url) -> Option<String> {
    url.host_str().map(str::to_owned)
}

/// Asked by the extension, before anything is loaded.
pub async fn offer(url: &Url, page: Option<String>, secrets: Secrets) -> Result<Offer> {
    let client = transfer::client(false)?;
    let asker = Asker { client, page, secrets, host: host_of(url) };
    let look = async {
        let (manifest, title) = asker.look(url).await?;
        // Only the list of the pieces says how long an HLS video is, and whether it is over.
        let seconds = match (manifest.seconds, manifest.pictures.first()) {
            (None, Some(Picture { place: place @ Place::List(_), .. })) => {
                Some(asker.pieces(place).await?.1 as u64)
            }
            (seconds, _) => seconds,
        };
        Ok((manifest, title, seconds))
    };
    let (manifest, title, seconds) =
        look.await.map_err(|failure: Failure| anyhow::anyhow!("{}", failure.text()))?;
    let heights = manifest.pictures.iter().filter_map(|picture| {
        let size = seconds.map(|seconds| picture.rate / 8 * seconds).filter(|size| *size > 0);
        Some(Height { height: picture.height?, size })
    });
    Ok(Offer {
        title: title.unwrap_or_else(|| title_from(url)),
        seconds,
        heights: heights.collect(),
        has_audio: manifest.sound.is_some(),
    })
}

/// The files of the pieces, whether the clock starts anew with each, and what is taken out of them.
type Input = (Vec<(PathBuf, bool)>, Vec<Kind>);

/// What is loaded for one of the two, and what is taken out of it.
struct Track {
    pieces: Vec<Piece>,
    takes: Vec<Kind>,
}

/// A video that is about to be loaded.
pub struct Found {
    pub title: String,
    pub size: Option<u64>,
    tracks: Vec<Track>,
    is_file: bool,
    is_sound: bool,
    user_agent: Option<String>,
}

pub struct Job<'a> {
    pub client: &'a Client,
    pub limiter: &'a Arc<Limiter>,
    pub url: &'a Url,
    pub page: Option<String>,
    pub secrets: Secrets,
    pub quality: Quality,
    pub connections: Option<usize>,
    pub cancel: &'a CancellationToken,
}

impl Job<'_> {
    fn asker(&self) -> Asker {
        Asker {
            client: self.client.clone(),
            page: self.page.clone(),
            secrets: self.secrets.clone(),
            host: host_of(self.url),
        }
    }

    pub async fn find(&self) -> Result<Found, Failure> {
        tokio::select! {
            () = self.cancel.cancelled() => Err(Failure::Stopped),
            found = self.search() => found,
        }
    }

    async fn search(&self) -> Result<Found, Failure> {
        let asker = self.asker();
        let (manifest, title) = asker.look(self.url).await?;
        let asker = asker.with(&manifest.user_agent);
        let title = title.unwrap_or_else(|| title_from(self.url));
        let picture = match self.quality {
            Quality::Height(most) => {
                let fits = |picture: &&Picture| picture.height.is_none_or(|height| height <= most);
                // Too large is better than nothing.
                manifest.pictures.iter().find(fits).or(manifest.pictures.last())
            }
            _ => manifest.pictures.first(),
        };
        let is_sound = self.quality == Quality::Audio;
        // Without a sound of its own, it is taken out of the smallest picture.
        let wanted: Vec<(&Place, Vec<Kind>)> = match (picture, &manifest.sound) {
            (_, Some(sound)) if is_sound => vec![(sound, vec![Kind::Sound])],
            (Some(_), None) if is_sound => {
                vec![(&manifest.pictures.last().unwrap().place, vec![Kind::Sound])]
            }
            (Some(Picture { place, sound: Some(sound), .. }), _) => {
                vec![(place, vec![Kind::Picture]), (sound, vec![Kind::Sound])]
            }
            (Some(picture), _) => vec![(&picture.place, vec![Kind::Picture, Kind::Sound])],
            (None, Some(sound)) => vec![(sound, vec![Kind::Sound])],
            (None, None) => return Err(Failure::Final(NOTHING.into())),
        };
        let is_file = matches!(wanted.as_slice(), [(Place::File(_), _)]) && !is_sound;
        let (mut tracks, mut length) = (Vec::new(), 0.);
        for (place, takes) in wanted {
            let (pieces, seconds) = asker.pieces(place).await?;
            length = f64::max(length, seconds);
            tracks.push(Track { pieces, takes });
        }
        let known: Option<u64> = tracks
            .iter()
            .flat_map(|track| &track.pieces)
            .map(|piece| piece.range.map(|(first, last)| last - first + 1))
            .sum();
        let length = manifest.seconds.map_or(length, |seconds| seconds as f64);
        let rate = picture.filter(|_| !is_sound).map_or(0, |picture| picture.rate);
        let guessed = Some((rate as f64 / 8. * length) as u64).filter(|size| *size > 0);
        let user_agent = manifest.user_agent;
        Ok(Found { title, size: known.or(guessed), tracks, is_file, is_sound, user_agent })
    }

    /// Loads it into the folder, which belongs to this download alone. Pieces that an earlier try left are kept.
    pub async fn load(&self, found: &Found, folder: &Path, live: &Arc<Live>) -> Result<PathBuf, Failure> {
        let disk = |error: std::io::Error| match error.kind() {
            std::io::ErrorKind::StorageFull => {
                Failure::Final("The disk is full. Make room, and then resume the download.".into())
            }
            _ => Failure::Final(format!("Could not write the file: {error}")),
        };
        let tracks: Vec<&[Piece]> = found.tracks.iter().map(|track| track.pieces.as_slice()).collect();
        keep_only_fitting(folder, &tracks).map_err(disk)?;

        let mut waiting = Vec::new();
        let mut here = 0;
        for (track, pieces) in tracks.iter().enumerate() {
            for (index, piece) in pieces.iter().enumerate() {
                let file = folder.join(format!("{track}-{index:06}"));
                match file.metadata() {
                    Ok(about) => here += about.len(),
                    Err(_) => waiting.push((piece.clone(), file)),
                }
            }
        }
        let total = tracks.iter().map(|pieces| pieces.len()).sum::<usize>();
        let work = Arc::new(Work {
            asker: self.asker().with(&found.user_agent),
            limiter: Arc::clone(self.limiter),
            done: AtomicUsize::new(total - waiting.len()),
            waiting,
            next: AtomicUsize::new(0),
            received: AtomicU64::new(here),
            total,
            is_exact: found.is_file,
            guessed: found.size,
            keys: Mutex::new(HashMap::new()),
            live: Arc::clone(live),
            cancel: self.cancel.child_token(),
        });
        work.show();
        let count = self.connections.unwrap_or(CONNECTIONS).min(work.waiting.len());
        live.note_connections(count);
        let mut workers = JoinSet::new();
        for _ in 0..count {
            workers.spawn_on(Arc::clone(&work).run(), &crew::next());
        }
        let mut result = Ok(());
        while let Some(ended) = workers.join_next().await {
            let ended = ended.unwrap_or_else(|error| Err(Failure::Final(error.to_string())));
            if ended.is_err() && result.is_ok() {
                result = ended;
                work.cancel.cancel();
            }
        }
        if self.cancel.is_cancelled() {
            return Err(Failure::Stopped);
        }
        result?;

        let files = |track: usize| {
            let pieces = found.tracks[track].pieces.iter().enumerate();
            pieces.map(|(index, piece)| (folder.join(format!("{track}-{index:06}")), piece.breaks)).collect()
        };
        let inputs: Vec<Input> =
            (0..found.tracks.len()).map(|track| (files(track), found.tracks[track].takes.clone())).collect();
        let (folder, is_file, is_sound) = (folder.to_owned(), found.is_file, found.is_sound);
        let goes_on = Arc::new(AtomicBool::new(true));
        let asked = Arc::clone(&goes_on);
        let joining = tokio::task::spawn_blocking(move || {
            put_together(inputs, &folder, is_file, is_sound, &|| asked.load(Ordering::Relaxed))
        });
        tokio::pin!(joining);
        let joined = tokio::select! {
            joined = &mut joining => joined,
            () = self.cancel.cancelled() => {
                goes_on.store(false, Ordering::Relaxed);
                // It still has the files open, and they may be about to be deleted.
                _ = joining.await;
                return Err(Failure::Stopped);
            }
        };
        let joined = joined.map_err(anyhow::Error::from).flatten();
        joined.map_err(|error| match error.downcast::<std::io::Error>() {
            Ok(error) => disk(error),
            Err(error) => Failure::Final(format!("{error:#}")),
        })
    }
}

/// Another list than the last time means other pieces. The addresses often carry a new pass each time, so only the
/// path counts.
fn keep_only_fitting(folder: &Path, tracks: &[&[Piece]]) -> std::io::Result<()> {
    let mut sum = Sha256::new();
    for (track, piece) in
        tracks.iter().enumerate().flat_map(|(track, pieces)| pieces.iter().map(move |one| (track, one)))
    {
        sum.update(format!("{track} {} {:?}\n", piece.url.path(), piece.range));
    }
    let sum: String = sum.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    let note = folder.join("pieces");
    if fs::read_to_string(&note).is_ok_and(|before| before == sum) {
        return Ok(());
    }
    for entry in fs::read_dir(folder)? {
        fs::remove_file(entry?.path())?;
    }
    fs::write(note, sum)
}

fn put_together(
    inputs: Vec<Input>,
    folder: &Path,
    is_file: bool,
    is_sound: bool,
    goes_on: &dyn Fn() -> bool,
) -> Result<PathBuf> {
    let as_they_are = |ending: &str| -> Result<PathBuf> {
        let path = folder.join(format!("video.{ending}"));
        let mut output = fs::File::create(&path)?;
        for (piece, _) in &inputs[0].0 {
            anyhow::ensure!(goes_on(), "stopped");
            std::io::copy(&mut fs::File::open(piece)?, &mut output)?;
        }
        Ok(path)
    };
    if is_file {
        let mut first = [0; 4];
        _ = std::io::Read::read(&mut fs::File::open(&inputs[0].0[0].0)?, &mut first)?;
        return as_they_are(if first == [0x1A, 0x45, 0xDF, 0xA3] { "webm" } else { "mp4" });
    }
    let path = folder.join(if is_sound { "video.m4a" } else { "video.mp4" });
    let sources = inputs.iter().map(|(files, takes)| Ok((join::Pieces::new(files.clone())?, takes.clone())));
    let sources = sources.collect::<std::io::Result<Vec<_>>>()?;
    match join::join(sources, &path, goes_on) {
        // Pieces of this kind one after the other are a file too, only one that fewer players know.
        Err(error) if inputs.len() == 1 && !is_sound && error.to_string() == packets::UNKNOWN => {
            let first = fs::read(&inputs[0].0[0].0)?;
            anyhow::ensure!(first.first() == Some(&0x47), error);
            fs::remove_file(&path)?;
            as_they_are("ts")
        }
        result => result.map(|()| path),
    }
}

/// What all connections share.
struct Work {
    asker: Asker,
    limiter: Arc<Limiter>,
    waiting: Vec<(Piece, PathBuf)>,
    next: AtomicUsize,
    done: AtomicUsize,
    total: usize,
    received: AtomicU64,
    /// The size is known and not a guess.
    is_exact: bool,
    guessed: Option<u64>,
    keys: Mutex<HashMap<Url, [u8; 16]>>,
    live: Arc<Live>,
    cancel: CancellationToken,
}

impl Work {
    /// The pieces that are here tell how large the rest will be.
    fn show(&self) {
        let received = self.received.load(Ordering::Relaxed);
        let done = self.done.load(Ordering::Relaxed);
        let from_pieces = (done * 20 >= self.total && done > 0)
            .then(|| (received as u128 * self.total as u128 / done as u128) as u64);
        let size = if self.is_exact { self.guessed } else { from_pieces.or(self.guessed) };
        self.live.show_progress(received, size);
    }

    async fn run(self: Arc<Self>) -> Result<(), Failure> {
        while let Some((piece, file)) = self.waiting.get(self.next.fetch_add(1, Ordering::Relaxed)) {
            tokio::select! {
                () = self.cancel.cancelled() => return Err(Failure::Stopped),
                result = self.load(piece, file) => result?,
            }
        }
        Ok(())
    }

    async fn load(&self, piece: &Piece, file: &Path) -> Result<(), Failure> {
        let mut tries = 0;
        let bytes = loop {
            let counted = AtomicU64::new(0);
            let arrived = |bytes: usize| {
                counted.fetch_add(bytes as u64, Ordering::Relaxed);
                self.received.fetch_add(bytes as u64, Ordering::Relaxed);
                self.show();
            };
            let most = LARGEST_PIECE;
            let result = self.asker.bytes(&piece.url, piece.range, most, &arrived, Some(&self.limiter)).await;
            let (failure, wait) = match result {
                Ok((bytes, _)) => break bytes,
                Err(Failure::Passing(reason, wait)) if tries + 1 < TRIES => (reason, wait),
                Err(failure) => return Err(failure),
            };
            self.received.fetch_sub(counted.load(Ordering::Relaxed), Ordering::Relaxed);
            self.live.note_break();
            _ = failure;
            let wait = wait.unwrap_or(Duration::from_millis(500 << tries));
            tokio::time::sleep(wait.min(Duration::from_secs(60))).await;
            tries += 1;
        };
        let bytes = match &piece.key {
            Some(key) => self.decrypt(key, bytes).await?,
            None => bytes,
        };
        let file = file.to_owned();
        let written = tokio::task::spawn_blocking(move || {
            // Its name says that it is whole.
            let new = file.with_extension("new");
            fs::write(&new, bytes)?;
            fs::rename(new, file)
        });
        let written = written.await.map_err(std::io::Error::other).flatten();
        written.map_err(|error| match error.kind() {
            std::io::ErrorKind::StorageFull => {
                Failure::Final("The disk is full. Make room, and then resume the download.".into())
            }
            _ => Failure::Final(format!("Could not write the file: {error}")),
        })?;
        self.done.fetch_add(1, Ordering::Relaxed);
        self.show();
        Ok(())
    }

    async fn decrypt(&self, key: &Key, mut bytes: Vec<u8>) -> Result<Vec<u8>, Failure> {
        let secret = {
            // Held while it is asked for, so that all connections together ask once.
            let mut keys = self.keys.lock().await;
            match keys.get(&key.url) {
                Some(secret) => *secret,
                None => {
                    let (secret, _) = self.asker.bytes(&key.url, None, 1024, &|_| {}, None).await?;
                    let secret: [u8; 16] = secret
                        .try_into()
                        .map_err(|_| Failure::Final("The key of the video cannot be read".into()))?;
                    keys.insert(key.url.clone(), secret);
                    secret
                }
            }
        };
        let length = cbc::Decryptor::<aes::Aes128>::new(&secret.into(), &key.start.into())
            .decrypt_padded::<Pkcs7>(&mut bytes)
            .map_err(|_| Failure::Final("The video is damaged".into()))?
            .len();
        bytes.truncate(length);
        Ok(bytes)
    }
}

/// The title with the ending of the file that came.
pub fn name_for(title: &str, file: &Path) -> String {
    let ending = file.extension().and_then(|ending| ending.to_str()).unwrap_or("mp4");
    name::sanitize(&format!("{title}.{ending}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn a_video_is_known_by_its_address() {
        assert!(
            is_video_page(&url("https://vimeo.com/1"))
                && is_video_page(&url("https://a.example/live.M3U8?x"))
        );
        for other in ["https://vimeo.com/", "https://notvimeo.com/1", "https://a.example/x.mp4"] {
            assert!(!is_video_page(&url(other)), "{other}");
        }
    }

    #[test]
    fn a_page_names_its_video() {
        let page = r#"<title>A &amp; B
            film</title><video src="small.mp4"><script>x = {"hls":"https:\/\/b.example\/v\/main.m3u8?a=1\u0026b=2"}"#;
        let base = url("https://a.example/films/");
        assert_eq!(video_in(page, &base), Some(url("https://b.example/v/main.m3u8?a=1&b=2")));
        assert_eq!(
            video_in("<video src='small.mp4'>", &base),
            Some(url("https://a.example/films/small.mp4"))
        );
        assert_eq!(video_in("about .m3u8 lists", &base), None);
        assert_eq!(title_of(page).unwrap(), "A & B film");
    }

    /// `DOWNSPOUT_PIECES` is a folder with the pieces of one track. Whatever a server sends, the joining must not
    /// panic or fill the memory.
    #[test]
    #[ignore = "needs pieces"]
    fn broken_pieces_only_give_errors() {
        let Ok(source) = std::env::var("DOWNSPOUT_PIECES") else { return };
        let mut pieces: Vec<PathBuf> =
            fs::read_dir(source).unwrap().map(|entry| entry.unwrap().path()).collect();
        pieces.sort();
        let folder = std::env::temp_dir().join(format!("downspout-broken-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut seed = 7_u64;
        let mut random = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % below as u64) as usize
        };
        let mut good = 0;
        for _ in 0..12000 {
            let mut files = Vec::new();
            for (index, piece) in pieces.iter().take(2).enumerate() {
                let mut bytes = fs::read(piece).unwrap();
                for _ in 0..random(12) {
                    // Mostly near the front, where the tables are.
                    let reach = if random(2) == 0 { 1500 } else { bytes.len() };
                    let place = random(reach.min(bytes.len()));
                    bytes[place] = random(256) as u8;
                }
                if random(4) == 0 {
                    bytes.truncate(random(bytes.len()));
                }
                let file = folder.join(index.to_string());
                fs::write(&file, bytes).unwrap();
                files.push((file, random(5) == 0));
            }
            let pieces = join::Pieces::new(files).unwrap();
            let all = vec![Kind::Picture, Kind::Sound];
            good += usize::from(join::join(vec![(pieces, all)], &folder.join("out"), &|| true).is_ok());
        }
        println!("{good} of 12000 could be joined");
        fs::remove_dir_all(folder).unwrap();
    }
}
