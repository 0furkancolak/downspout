//! One file over several connections.
//!
//! The first answer of the server is the first connection already. Every other connection takes half of the longest
//! part that is left, and does so again when it is done, so that all of them stay busy until the end. All write into
//! one file, each at its own place.

use std::{
    fs::File,
    io,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use reqwest::{
    Client, RequestBuilder, Response, StatusCode, Url,
    header::{
        ACCEPT_ENCODING, ACCEPT_RANGES, AUTHORIZATION, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE,
        COOKIE, ETAG, HeaderName, IF_RANGE, LAST_MODIFIED, RANGE, REFERER, RETRY_AFTER, SERVER, USER_AGENT,
    },
};
use serde::{Deserialize, Serialize};
use tokio::{
    task::{JoinHandle, JoinSet},
    time::{Instant, sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use super::{limit::Limiter, name};
use crate::platform;

/// A connection costs a round trip or more, so smaller pieces are not worth one.
const SMALLEST_PART: u64 = 128 * 1024;

/// Written at once, so that the disk has less to do. A crash loses at most two of them for each connection. Larger
/// ones were not faster, and with 32 connections they took hundreds of megabytes.
const BUFFER: usize = 512 * 1024;

pub(super) const LONGEST_SILENCE: Duration = Duration::from_secs(30);
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// In a row without a single byte. With the waits between them, a connection that is gone for some minutes comes back.
const TRIES: u32 = 20;

/// For a connection that has others beside it. Many servers allow only a few.
const TRIES_BESIDE_OTHERS: u32 = 2;

/// Without a chosen number a download begins with one connection for so many bytes, up to this many of them, and gets
/// more for as long as that makes it faster.
const BYTES_FOR_ONE: u64 = 4 * 1024 * 1024;
const MOST_AT_FIRST: u64 = 16;

/// Many servers shut out whoever opens more.
pub const MOST_CONNECTIONS: usize = 32;

/// How often it looks whether the last connections made it faster.
const GROWTH_STEP: Duration = Duration::from_millis(500);

/// So many looks without a gain end the growth. The first can come before new connections reached their speed.
const FLAT_STEPS: u32 = 3;

/// Twice the connections have to bring at least this much, or they only burden the server.
const WORTH_GROWING: f64 = 1.1;

/// Over this time a connection is compared with what is usual for this download.
const WATCH: Duration = Duration::from_secs(2);

/// One that is so many times slower than usual is replaced by a new one.
const LAME: f64 = 8.;

/// For each part. A server that is slow on purpose must not be asked again and again.
const REPLACEMENTS: u32 = 3;

/// A connection asks for as much as it brings in this time. When it has read all it asked for, it can ask again
/// without a new greeting and without getting up to speed again. Shorter ones would wait for answers too often.
const PIECE: Duration = Duration::from_secs(3);
const SMALLEST_PIECE: u64 = 4 * 1024 * 1024;
const LARGEST_PIECE: u64 = 64 * 1024 * 1024;

/// After this silence a connection without work takes over what another one waits for. Twice as long each time, so that
/// a server that always takes long is not asked for ever.
const TAKEOVER: Duration = Duration::from_millis(700);

/// With a server that is far away everything takes longer. A new connection needs about so many times what an answer
/// takes until it has its speed.
const ANSWERS_TO_START: f64 = 8.;

/// An answer that is there sooner is left alone. Whoever takes a part of it has to ask first, and the connection that
/// brings it has to be closed.
const WORTH_CUTTING: Duration = Duration::from_millis(400);

/// How often a connection without work looks for some, and one that hears nothing whether its work was taken.
const LOOK: Duration = Duration::from_millis(100);

/// The end of a file whose size the server does not say.
const UNKNOWN_END: u64 = u64::MAX;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The person paused it.
    Stopped,
    /// Trying again can help.
    Passing(String, Option<Duration>),
    /// Trying again gives the same.
    Final(String),
    /// The server has another file now, so what is here does not fit.
    Changed,
    /// The server sends only the whole file.
    NoRanges,
}

impl Failure {
    pub fn text(&self) -> String {
        match self {
            Self::Stopped => "Stopped".into(),
            Self::Passing(text, _) | Self::Final(text) => text.clone(),
            Self::Changed => "The file on the server has changed. Start again from the beginning.".into(),
            Self::NoRanges => {
                "The server cannot continue this download. Start again from the beginning.".into()
            }
        }
    }
}

/// What is asked for, with what only this person may know. Never written to the disk.
#[derive(Clone, Debug, Default)]
pub struct Secrets {
    pub cookie: Option<String>,
    pub authorization: Option<String>,
    pub user_agent: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Source {
    pub url: Url,
    pub page: Option<String>,
    pub secrets: Secrets,
}

impl Source {
    pub(super) fn request(&self, client: &Client) -> RequestBuilder {
        // A packed answer would have another length than the file.
        let mut request = client.get(self.url.clone()).header(ACCEPT_ENCODING, "identity");
        let secrets = &self.secrets;
        let headers: [(HeaderName, &Option<String>); 4] = [
            (REFERER, &self.page),
            (COOKIE, &secrets.cookie),
            (AUTHORIZATION, &secrets.authorization),
            (USER_AGENT, &secrets.user_agent),
        ];
        for (name, value) in headers {
            if let Some(value) = value {
                request = request.header(name, value);
            }
        }
        request
    }

    /// Asks for the first piece, which shows whether the server sends parts. One that does not sends everything.
    pub async fn open(&self, client: &Client, wants_parts: bool) -> Result<(Head, Response), Failure> {
        if wants_parts {
            let range = format!("bytes=0-{}", SMALLEST_PIECE - 1);
            let response = send(self.request(client).header(RANGE, range)).await?;
            let is_partial = response.status() == StatusCode::PARTIAL_CONTENT;
            // An empty file has no first byte.
            if response.status() != StatusCode::RANGE_NOT_SATISFIABLE {
                check_status(&response)?;
                let head = Head::read(&response);
                // A piece of a file whose size nobody knows would look like all of it.
                if head.size.is_some() || !is_partial {
                    return Ok((head, response));
                }
            }
        }
        let response = send(self.request(client)).await?;
        check_status(&response)?;
        Ok((Head::read(&response), response))
    }
}

pub fn client() -> reqwest::Result<Client> {
    let redirects = reqwest::redirect::Policy::custom(|attempt| {
        let was_safe = attempt.previous().last().is_some_and(|url| url.scheme() == "https");
        if was_safe && attempt.url().scheme() != "https" {
            attempt.error("the server leads from https to an address without encryption")
        } else if attempt.previous().len() > 10 {
            attempt.error("too many redirects")
        } else {
            attempt.follow()
        }
    });
    Client::builder()
        .user_agent(concat!("Downspout/", env!("CARGO_PKG_VERSION")))
        // With HTTP/2 all parts would share one connection, and with it one speed.
        .http1_only()
        .referer(false)
        .redirect(redirects)
        .connect_timeout(Duration::from_secs(20))
        .pool_idle_timeout(Duration::from_secs(15))
        .build()
}

pub(super) async fn send(request: RequestBuilder) -> Result<Response, Failure> {
    match timeout(LONGEST_SILENCE * 2, request.send()).await {
        Ok(Ok(response)) => Ok(response),
        Ok(Err(error)) if error.is_builder() || error.is_redirect() => Err(Failure::Final(explain(error))),
        Ok(Err(error)) => Err(Failure::Passing(explain(error), None)),
        Err(_) => Err(Failure::Passing("The server does not answer".into(), None)),
    }
}

/// The innermost reason. The address is left out, because it can hold a secret.
pub(super) fn explain(error: reqwest::Error) -> String {
    let is_connect = error.is_connect();
    let host = error.url().and_then(|url| url.host_str()).unwrap_or("the server").to_owned();
    let error = error.without_url();
    let mut reason: &dyn std::error::Error = &error;
    while let Some(source) = reason.source() {
        reason = source;
    }
    match is_connect {
        true => format!("Could not connect to {host}: {reason}"),
        false => format!("The transfer broke off: {reason}"),
    }
}

pub(super) fn check_status(response: &Response) -> Result<(), Failure> {
    let status = response.status();
    if status.is_success() {
        return Ok(());
    }
    let number = status.as_u16();
    Err(match number {
        401 | 403 => Failure::Final(format!(
            "The server refuses access ({number}). If it needs a login, start the download from the browser again."
        )),
        404 | 410 => Failure::Final(format!("The server does not have this file ({number})")),
        408 | 425 | 429 | 500..=599 => {
            let wait =
                text_of(response, RETRY_AFTER).and_then(|text| text.parse().ok()).map(Duration::from_secs);
            Failure::Passing(format!("The server is busy or has a problem ({number})"), wait)
        }
        _ => Failure::Final(format!("The server answered with {status}")),
    })
}

fn text_of(response: &Response, header: HeaderName) -> Option<String> {
    // Not `to_str`, which refuses the letters outside ASCII that some servers put into names.
    let value = response.headers().get(header)?;
    Some(String::from_utf8_lossy(value.as_bytes()).into_owned())
}

/// What the first answer says about the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    pub name: String,
    pub size: Option<u64>,
    pub is_resumable: bool,
    pub validator: Option<String>,
}

impl Head {
    fn read(response: &Response) -> Self {
        let header = text_of(response, CONTENT_DISPOSITION);
        let name = header.and_then(|header| name::from_header(&header));
        let is_partial = response.status() == StatusCode::PARTIAL_CONTENT;
        let size = if is_partial {
            text_of(response, CONTENT_RANGE).and_then(|range| read_range(&range)).and_then(|(_, total)| total)
        } else {
            text_of(response, CONTENT_LENGTH).and_then(|length| length.parse().ok())
        };
        let offers_ranges = text_of(response, ACCEPT_RANGES).is_some_and(|unit| unit.trim() == "bytes");
        Self {
            name: name.unwrap_or_else(|| name::from_url(response.url())),
            size,
            is_resumable: size.is_some_and(|size| size > 0) && (is_partial || offers_ranges),
            validator: validator(response),
        }
    }
}

/// What tells this version of the file from another one. A weak tag does not promise equal bytes.
fn validator(response: &Response) -> Option<String> {
    text_of(response, ETAG).filter(|tag| !tag.starts_with("W/")).or_else(|| text_of(response, LAST_MODIFIED))
}

/// The first byte and the size of the whole file, of "bytes 0-99/1000".
fn read_range(header: &str) -> Option<(u64, Option<u64>)> {
    let (range, total) = header.trim().strip_prefix("bytes")?.trim().split_once('/')?;
    let first = range.split_once('-')?.0.trim().parse().ok()?;
    Some((first, total.trim().parse().ok()))
}

/// A stretch of the file. `written` is the first byte that is not on the disk yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub start: u64,
    pub written: u64,
    pub end: u64,
}

#[derive(Clone, Copy, Debug)]
struct LivePart {
    saved: Part,
    /// The first byte that has not arrived. What lies between it and `written` waits in memory.
    next: u64,
    is_taken: bool,
    /// The end of what the connection has asked the server for.
    asked: u64,
    /// When it asked, and for the bytes from where.
    since: (Instant, u64),
    /// When bytes came, or when somebody began to wait for them.
    heard: Instant,
    takeovers: u32,
}

impl LivePart {
    fn new(saved: Part, is_taken: bool) -> Self {
        Self {
            saved,
            next: saved.written,
            is_taken,
            asked: saved.written,
            since: (Instant::now(), saved.written),
            heard: Instant::now(),
            takeovers: 0,
        }
    }

    /// How long the connection still needs at the speed it has had. None before its first byte.
    fn time_left(&self) -> Option<Duration> {
        let bytes = self.next - self.since.1;
        let speed = bytes as f64 / self.since.0.elapsed().as_secs_f64().max(0.001);
        (bytes > 0).then(|| Duration::from_secs_f64((self.saved.end - self.next) as f64 / speed.max(1.)))
    }

    fn is_busy(&self) -> bool {
        self.is_taken && self.next < self.saved.end
    }
}

/// What a running transfer shows to the window while it works.
#[derive(Default)]
pub struct Live {
    parts: Mutex<Vec<LivePart>>,
    /// The bytes a second that one connection usually brings.
    usual: Mutex<f64>,
    /// The seconds between a question and the begin of its answer.
    answer: Mutex<f64>,
    story: Mutex<Story>,
}

/// What happened on the way, for those who want to know.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Story {
    /// Who answers in the end, after all redirects.
    pub host: String,
    pub address: Option<SocketAddr>,
    /// What the server says it is.
    pub software: Option<String>,
    /// From a question to the begin of its answer.
    pub answer: Duration,
    pub questions: u32,
    /// Connections that were far slower than the others.
    pub replaced: u32,
    /// Work taken from a silent connection.
    pub taken_over: u32,
    pub broken: u32,
    /// The most at the same time.
    pub connections: usize,
}

/// For the window: where it begins, how far it is, where it ends, and whether a connection works on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub start: u64,
    pub next: u64,
    pub end: u64,
    pub is_active: bool,
    /// Bytes in a second since its last question.
    pub speed: u64,
}

impl Live {
    pub fn story(&self) -> Story {
        let answer = Duration::from_secs_f64(*self.answer.lock().unwrap());
        Story { answer, ..self.story.lock().unwrap().clone() }
    }

    pub fn note_answer(&self, response: &Response) {
        let mut story = self.story.lock().unwrap();
        story.questions += 1;
        story.host = response.url().host_str().unwrap_or_default().to_owned();
        story.address = response.remote_addr();
        story.software = text_of(response, SERVER);
    }

    pub fn set(&self, parts: &[Part]) {
        *self.parts.lock().unwrap() = parts.iter().map(|part| LivePart::new(*part, false)).collect();
    }

    pub fn note_connections(&self, count: usize) {
        self.story.lock().unwrap().connections = count;
    }

    pub fn note_break(&self) {
        self.story.lock().unwrap().broken += 1;
    }

    /// For a video, whose pieces are files of their own.
    pub fn show_progress(&self, received: u64, size: Option<u64>) {
        let end = size.unwrap_or(UNKNOWN_END).max(received);
        let mut parts = self.parts.lock().unwrap();
        // It counts from less again after a pause.
        let since = parts.first().map(|part| part.since).filter(|since| since.1 <= received);
        let mut part = LivePart::new(Part { start: 0, written: received, end }, true);
        part.since = since.unwrap_or(part.since);
        *parts = vec![part];
    }

    /// Only what is on the disk.
    pub fn saved(&self) -> Vec<Part> {
        self.parts.lock().unwrap().iter().map(|part| part.saved).collect()
    }

    pub fn received(&self) -> u64 {
        self.parts.lock().unwrap().iter().map(|part| part.next - part.saved.start).sum()
    }

    pub fn stretches(&self) -> Vec<Stretch> {
        let parts = self.parts.lock().unwrap();
        let stretches = parts.iter().map(|part| Stretch {
            start: part.saved.start,
            next: part.next,
            end: part.saved.end,
            is_active: part.is_taken,
            speed: ((part.next - part.since.1) as f64 / part.since.0.elapsed().as_secs_f64().max(0.001))
                as u64,
        });
        stretches.collect()
    }

    pub fn connections(&self) -> usize {
        self.parts.lock().unwrap().iter().filter(|part| part.is_taken).count()
    }

    /// Whether a connection is far slower than the others, or than they were before they were done.
    fn is_lame(&self, speed: f64) -> bool {
        let mut usual = self.usual.lock().unwrap();
        let is_lame = speed * LAME < *usual;
        // Also with the lame ones: when the whole line gets slow, that becomes usual.
        *usual = if *usual == 0. { speed } else { *usual * 0.9 + speed * 0.1 };
        is_lame
    }

    fn answered(&self, time: Duration) {
        let mut answer = self.answer.lock().unwrap();
        let time = time.as_secs_f64();
        *answer = if *answer == 0. { time } else { *answer * 0.8 + time * 0.2 };
    }

    fn is_complete(&self) -> bool {
        self.parts.lock().unwrap().iter().all(|part| part.saved.written == part.saved.end)
    }

    /// A part that nobody works on, or else the second half of the longest one, or else what a silent connection waits
    /// for.
    fn take(&self) -> Option<usize> {
        let mut parts = self.parts.lock().unwrap();
        let is_waiting = |part: &LivePart| !part.is_taken && part.next < part.saved.end;
        if let Some(index) = parts.iter().position(is_waiting) {
            parts[index].is_taken = true;
            parts[index].heard = Instant::now();
            return Some(index);
        }
        let start = Duration::from_secs_f64(*self.answer.lock().unwrap() * ANSWERS_TO_START);
        let known = |part: &&LivePart| part.saved.end != UNKNOWN_END;
        let numbered = || parts.iter().enumerate().filter(|(_, part)| known(part) && part.is_busy());
        let middle = |part: &LivePart| part.next + (part.saved.end - part.next) / 2;
        let is_worth_it = |part: &LivePart| {
            part.saved.end - part.next >= SMALLEST_PART
                && part.time_left().is_some_and(|time| time >= start.max(WORTH_CUTTING))
        };
        // What was asked for already is left alone. A small rest is not worth a connection that still has to start,
        // unless it belongs to the one that needs longest anyway.
        let not_asked = |part: &LivePart| part.saved.end.saturating_sub(part.asked);
        let longest = numbered().max_by_key(|(_, part)| part.saved.end - part.next)?.0;
        let has_more = numbered().filter(|(index, part)| {
            not_asked(part) >= if *index == longest { 2 * SMALLEST_PART } else { SMALLEST_PIECE }
        });
        let (from, at, takeovers) =
            if let Some((longest, part)) = has_more.max_by_key(|(_, part)| part.saved.end - part.next) {
                (longest, middle(part).max(part.asked), 0)
            } else if let Some((slowest, part)) =
                numbered().filter(|(_, part)| is_worth_it(part)).max_by_key(|(_, part)| part.time_left())
            {
                (slowest, middle(part), 0)
            } else {
                let is_silent = |part: &LivePart| {
                    part.heard.elapsed() >= start.max(TAKEOVER) * 2u32.pow(part.takeovers.min(6))
                };
                let (silent, part) = numbered().find(|(_, part)| is_silent(part))?;
                self.story.lock().unwrap().taken_over += 1;
                (silent, part.next, part.takeovers + 1)
            };
        let from = &mut parts[from];
        let end = std::mem::replace(&mut from.saved.end, at);
        let mut part = LivePart::new(Part { start: at, written: at, end }, true);
        part.takeovers = takeovers;
        parts.push(part);
        Some(parts.len() - 1)
    }

    fn is_busy(&self) -> bool {
        self.parts.lock().unwrap().iter().any(LivePart::is_busy)
    }

    /// The first answer was asked for before there was a part. It brings `bytes`, or everything.
    fn asked_already(&self, index: usize, bytes: Option<u64>) {
        let part = &mut self.parts.lock().unwrap()[index];
        part.asked = bytes.map_or(part.saved.end, |bytes| part.next + bytes);
        part.heard = Instant::now();
        part.since = (part.heard, part.next);
    }

    /// The next piece for a connection of this speed, and the part it belongs to.
    fn ask(&self, index: usize, speed: f64) -> LivePart {
        let mut parts = self.parts.lock().unwrap();
        let known = parts.iter().filter(|part| part.saved.end != UNKNOWN_END);
        let left: u64 = known.map(|part| part.saved.end - part.next).sum();
        let connections = parts.iter().filter(|part| part.is_taken).count().max(1) as u64;
        // Smaller and smaller towards the end, so that all are done at about the same time.
        let share = left / (2 * connections);
        let piece = ((speed * PIECE.as_secs_f64()) as u64).min(share).clamp(SMALLEST_PIECE, LARGEST_PIECE);
        let part = &mut parts[index];
        let left = part.saved.end - part.next;
        // A crumb at the end is not worth a question of its own.
        part.asked = if left < piece + piece / 2 { part.saved.end } else { part.next + piece };
        part.heard = Instant::now();
        part.since = (part.heard, part.next);
        let mut story = self.story.lock().unwrap();
        story.connections = story.connections.max(connections as usize);
        *part
    }

    fn release(&self, index: usize) {
        let part = &mut self.parts.lock().unwrap()[index];
        part.is_taken = false;
        part.asked = part.saved.written;
        // What did not reach the disk has to come again.
        part.next = part.saved.written;
    }

    fn part(&self, index: usize) -> LivePart {
        self.parts.lock().unwrap()[index]
    }

    /// How many of the bytes that arrived still belong to this part. Its end can have moved since it was asked for.
    fn accept(&self, index: usize, bytes: usize) -> usize {
        let part = &mut self.parts.lock().unwrap()[index];
        let accepted = (bytes as u64).min(part.saved.end - part.next);
        part.next += accepted;
        part.heard = Instant::now();
        accepted as usize
    }

    fn wrote(&self, index: usize, bytes: usize) {
        self.parts.lock().unwrap()[index].saved.written += bytes as u64;
    }

    /// The server closed a file of unknown size.
    fn end_here(&self, index: usize) {
        let part = &mut self.parts.lock().unwrap()[index];
        part.saved.end = part.next;
    }
}

pub fn whole(size: Option<u64>) -> Part {
    Part { start: 0, written: 0, end: size.unwrap_or(UNKNOWN_END) }
}

/// Writes behind the back of a connection, so that it can receive meanwhile.
#[derive(Default)]
struct Writer {
    buffer: Vec<u8>,
    /// Written already, kept for its memory.
    spare: Vec<u8>,
    busy: Option<(usize, JoinHandle<io::Result<Vec<u8>>>)>,
}

/// Why a connection stopped without a failure.
enum Ended {
    /// Nothing of the part is left.
    Done,
    /// All that was asked for is there, and the part goes on.
    Piece,
    Lame,
}

pub struct Transfer {
    pub client: Client,
    pub source: Source,
    pub file: Arc<File>,
    pub live: Arc<Live>,
    pub limiter: Arc<Limiter>,
    pub cancel: CancellationToken,
    pub size: Option<u64>,
    pub validator: Option<String>,
    pub is_resumable: bool,
    /// None finds out how many are worth it.
    pub connections: Option<usize>,
}

impl Transfer {
    /// Until every byte is on the disk. `first` is the answer that already began, for the first part.
    pub async fn run(self, mut first: Option<Response>) -> Result<(), Failure> {
        let transfer = Arc::new(self);
        let mut wanted = match transfer.connections {
            _ if !transfer.is_resumable => 1,
            Some(connections) => connections.max(1),
            None => (transfer.size.unwrap_or(0) / BYTES_FOR_ONE).clamp(2, MOST_AT_FIRST) as usize,
        };
        let mut grows = transfer.is_resumable && transfer.connections.is_none();
        loop {
            let before = transfer.live.received();
            let mut workers = JoinSet::new();
            // All are taken before the first one asks. What it asks for is not there to take any more.
            let indexes: Vec<usize> = (0..wanted).map_while(|_| transfer.live.take()).collect();
            for index in indexes {
                // The first answer goes to the first part.
                workers.spawn(Arc::clone(&transfer).work(index, first.take()));
            }
            let mut failure = None;
            let (mut measured, mut best, mut flat) = ((Instant::now(), before), 0., 0);
            loop {
                let ended = tokio::select! {
                    ended = workers.join_next() => ended,
                    () = tokio::time::sleep_until(measured.0 + GROWTH_STEP), if grows => {
                        let now = (Instant::now(), transfer.live.received());
                        let new = now.1.saturating_sub(measured.1) as f64 / (now.0 - measured.0).as_secs_f64();
                        measured = now;
                        if new > best * WORTH_GROWING {
                            (best, flat) = (new, 0);
                            for _ in 0..wanted {
                                let Some(index) = transfer.live.take() else { break };
                                workers.spawn(Arc::clone(&transfer).work(index, None));
                            }
                            wanted *= 2;
                        } else if new > 0. {
                            // Far servers need a while for the first byte.
                            flat += 1;
                        }
                        // With a speed limit there is nothing to win.
                        grows = flat < FLAT_STEPS && wanted < MOST_CONNECTIONS && !transfer.limiter.is_on();
                        continue;
                    }
                };
                let Some(ended) = ended else { break };
                match ended {
                    Ok(Ok(())) => {}
                    // The others take over what it left. A server that turns one away wants no more of them.
                    Ok(Err(error @ (Failure::Passing(..) | Failure::NoRanges))) => {
                        failure = Some(error);
                        grows = false;
                    }
                    Ok(Err(error)) => {
                        // Dropping the rest would lose what waits in memory.
                        transfer.cancel.cancel();
                        while workers.join_next().await.is_some() {}
                        return Err(error);
                    }
                    Err(error) => failure = Some(Failure::Final(error.to_string())),
                }
                // Some may still wait for an answer that nobody needs any more.
                if transfer.live.is_complete() {
                    break;
                }
            }
            if transfer.live.is_complete() {
                return Ok(());
            }
            if transfer.cancel.is_cancelled() {
                return Err(Failure::Stopped);
            }
            // A connection can give up just after the last other one found nothing left to do.
            if !transfer.is_resumable || transfer.live.received() <= before {
                return Err(failure.unwrap_or(Failure::Passing("The transfer broke off".into(), None)));
            }
        }
    }

    async fn work(self: Arc<Self>, mut index: usize, mut first: Option<Response>) -> Result<(), Failure> {
        let mut speed = 0.;
        loop {
            let result = self.fetch(index, first.take(), &mut speed).await;
            self.live.release(index);
            result?;
            if !self.is_resumable {
                return Ok(());
            }
            index = loop {
                if let Some(next) = self.live.take() {
                    break next;
                }
                if !self.live.is_busy() {
                    return Ok(());
                }
                tokio::select! {
                    () = self.cancel.cancelled() => return Err(Failure::Stopped),
                    () = sleep(LOOK) => {}
                }
            };
        }
    }

    /// One part, again and again until it is there.
    async fn fetch(&self, index: usize, mut first: Option<Response>, speed: &mut f64) -> Result<(), Failure> {
        let (mut failures, mut replacements) = (0, 0);
        loop {
            let before = self.live.part(index).saved.written;
            let can_replace = replacements < REPLACEMENTS;
            let (text, wait) = match self.try_fetch(index, first.take(), speed, can_replace).await {
                Ok(Ended::Done) => return Ok(()),
                Ok(Ended::Piece) => {
                    failures = 0;
                    continue;
                }
                Ok(Ended::Lame) => {
                    replacements += 1;
                    self.live.story.lock().unwrap().replaced += 1;
                    continue;
                }
                Err(Failure::Passing(text, wait)) if self.is_resumable => (text, wait),
                Err(failure) => return Err(failure),
            };
            self.live.story.lock().unwrap().broken += 1;
            let part = self.live.part(index);
            if part.saved.written > before {
                failures = 0;
            }
            failures += 1;
            let is_beside_others = self.live.connections() > 1;
            if failures >= if is_beside_others { TRIES_BESIDE_OTHERS } else { TRIES } {
                return Err(Failure::Passing(text, wait));
            }
            let wait = wait.unwrap_or(Duration::from_secs(1 << (failures - 1).min(5))).min(LONGEST_WAIT);
            tokio::select! {
                () = self.cancel.cancelled() => return Err(Failure::Stopped),
                () = sleep(wait) => {}
            }
        }
    }

    async fn try_fetch(
        &self,
        index: usize,
        first: Option<Response>,
        speed: &mut f64,
        can_replace: bool,
    ) -> Result<Ended, Failure> {
        let mut response = match first {
            Some(response) => {
                self.live.asked_already(index, response.content_length());
                response
            }
            None => {
                let part = self.live.ask(index, *speed);
                if part.next == part.saved.end {
                    return Ok(Ended::Done);
                }
                tokio::select! {
                    () = self.cancel.cancelled() => return Err(Failure::Stopped),
                    response = self.ask(part) => response?,
                }
            }
        };
        let mut writer = Writer::default();
        let begin = (Instant::now(), self.live.part(index).next);
        let received = self.receive(index, &mut response, &mut writer, can_replace).await;
        // Whatever ended it, what arrived is kept.
        self.write(index, &mut writer).await?;
        self.settle(index, &mut writer).await?;
        let bytes = self.live.part(index).next - begin.1;
        *speed = bytes as f64 / begin.0.elapsed().as_secs_f64().max(0.001);
        received
    }

    async fn ask(&self, part: LivePart) -> Result<Response, Failure> {
        let range = format!("bytes={}-{}", part.next, part.asked - 1);
        let mut request = self.source.request(&self.client).header(RANGE, range);
        if let Some(validator) = &self.validator {
            request = request.header(IF_RANGE, validator);
        }
        let begin = Instant::now();
        let response = send(request).await?;
        self.live.answered(begin.elapsed());
        self.live.note_answer(&response);
        if response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
            return Err(Failure::Changed);
        }
        check_status(&response)?;
        let is_same = self.validator.is_none() || self.validator == validator(&response);
        if response.status() != StatusCode::PARTIAL_CONTENT {
            return Err(if is_same { Failure::NoRanges } else { Failure::Changed });
        }
        match text_of(&response, CONTENT_RANGE).and_then(|range| read_range(&range)) {
            Some((first, total)) if first == part.next && (total.is_none() || total == self.size) => {
                Ok(response)
            }
            _ => Err(Failure::Changed),
        }
    }

    async fn receive(
        &self,
        index: usize,
        response: &mut Response,
        writer: &mut Writer,
        can_replace: bool,
    ) -> Result<Ended, Failure> {
        let can_replace = can_replace && self.is_resumable;
        let (mut last_write, mut last_chunk) = (Instant::now(), Instant::now());
        let mut watched = (Instant::now(), 0);
        loop {
            let chunk = tokio::select! {
                () = self.cancel.cancelled() => return Err(Failure::Stopped),
                chunk = timeout(LOOK, response.chunk()) => chunk,
            };
            let accepted = match chunk {
                Ok(Ok(Some(chunk))) => {
                    last_chunk = Instant::now();
                    let accepted = self.live.accept(index, chunk.len());
                    writer.buffer.extend_from_slice(&chunk[..accepted]);
                    accepted
                }
                Ok(Ok(None)) => {
                    let part = self.live.part(index);
                    if part.saved.end == UNKNOWN_END {
                        self.live.end_here(index);
                    } else if part.next < part.saved.end.min(part.asked) {
                        return Err(Failure::Passing("The server ended the transfer too early".into(), None));
                    }
                    let is_done = part.next == self.live.part(index).saved.end;
                    return Ok(if is_done { Ended::Done } else { Ended::Piece });
                }
                Ok(Err(error)) => return Err(Failure::Passing(explain(error), None)),
                Err(_) if last_chunk.elapsed() >= LONGEST_SILENCE => {
                    return Err(Failure::Passing("The server went silent".into(), None));
                }
                Err(_) => 0,
            };
            if writer.buffer.len() >= BUFFER || last_write.elapsed() >= Duration::from_secs(1) {
                self.write(index, writer).await?;
                last_write = Instant::now();
            }
            tokio::select! {
                () = self.cancel.cancelled() => return Err(Failure::Stopped),
                () = self.limiter.pay(accepted) => {}
            }
            let part = self.live.part(index);
            if part.next == part.asked {
                // The end of the answer was not read yet. Without it the connection cannot be used again.
                _ = timeout(LOOK, response.chunk()).await;
                let is_done = part.next == self.live.part(index).saved.end;
                return Ok(if is_done { Ended::Done } else { Ended::Piece });
            }
            if part.next == part.saved.end {
                return Ok(Ended::Done);
            }
            watched.1 += accepted;
            let time = watched.0.elapsed();
            if can_replace && time >= WATCH {
                // With a speed limit all are slow, and not all the same.
                if !self.limiter.is_on() && self.live.is_lame(watched.1 as f64 / time.as_secs_f64()) {
                    return Ok(Ended::Lame);
                }
                watched = (Instant::now(), 0);
            }
        }
    }

    /// Begins to write what has arrived. Waits only when the disk is still busy with what came before.
    async fn write(&self, index: usize, writer: &mut Writer) -> Result<(), Failure> {
        if writer.buffer.is_empty() {
            return Ok(());
        }
        self.settle(index, writer).await?;
        let mut content = std::mem::replace(&mut writer.buffer, std::mem::take(&mut writer.spare));
        let (file, place) = (Arc::clone(&self.file), self.live.part(index).saved.written);
        let bytes = content.len();
        let task = tokio::task::spawn_blocking(move || {
            platform::write_at(&file, &content, place)?;
            content.clear();
            Ok(content)
        });
        writer.busy = Some((bytes, task));
        Ok(())
    }

    async fn settle(&self, index: usize, writer: &mut Writer) -> Result<(), Failure> {
        let Some((bytes, task)) = writer.busy.take() else { return Ok(()) };
        match task.await {
            Ok(Ok(spare)) => {
                self.live.wrote(index, bytes);
                writer.spare = spare;
                Ok(())
            }
            Ok(Err(error)) if error.kind() == io::ErrorKind::StorageFull => {
                Err(Failure::Final("The disk is full. Make room, and then resume the download.".into()))
            }
            Ok(Err(error)) => Err(Failure::Final(format!("Could not write the file: {error}"))),
            Err(error) => Err(Failure::Final(error.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_read() {
        assert_eq!(read_range("bytes 5-99/1000"), Some((5, Some(1000))));
        assert_eq!(read_range("bytes 0-99/*"), Some((0, None)));
        assert_eq!(read_range("bytes */1000"), None);
        assert_eq!(read_range("rows 1-2/3"), None);
    }

    #[test]
    fn a_free_connection_takes_half_of_the_longest_part() {
        const PIECE: u64 = SMALLEST_PART;
        let live = Live::default();
        live.set(&[whole(Some(8 * PIECE))]);
        assert_eq!(live.take(), Some(0));
        assert_eq!(live.accept(0, 2 * PIECE as usize), 2 * PIECE as usize);
        assert_eq!(live.take(), Some(1));
        assert_eq!(live.saved()[1], Part { start: 5 * PIECE, written: 5 * PIECE, end: 8 * PIECE });
        // The first part gives nothing beyond its new end.
        assert_eq!(live.accept(0, 100 * PIECE as usize), 3 * PIECE as usize);
        assert_eq!(live.received(), 5 * PIECE);
        // What was not written comes again.
        live.release(0);
        assert_eq!(live.received(), 0);
        assert_eq!(live.take(), Some(0));
    }

    #[test]
    fn one_that_asked_for_everything_does_not_hide_what_others_have() {
        let live = Live::default();
        live.set(&[whole(Some(16 * SMALLEST_PIECE))]);
        assert_eq!((live.take(), live.take()), (Some(0), Some(1)));
        live.asked_already(0, None);
        live.accept(1, SMALLEST_PIECE as usize);
        assert_eq!(live.take(), Some(2));
    }

    #[test]
    fn a_connection_is_lame_beside_the_others_and_not_by_itself() {
        let live = Live::default();
        assert!(!live.is_lame(1000.));
        assert!(!live.is_lame(500.));
        assert!(live.is_lame(0.));
        // The whole line got slow.
        assert!((0..40).any(|_| !live.is_lame(10.)));
    }

    #[test]
    fn small_and_endless_files_are_not_split() {
        for size in [Some(2 * SMALLEST_PART - 1), None] {
            let live = Live::default();
            live.set(&[whole(size)]);
            assert_eq!(live.take(), Some(0));
            assert_eq!(live.take(), None);
        }
    }
}
