//! One file over several connections.
//!
//! The first answer of the server is the first connection already. Every other connection takes half of the longest
//! part that is left, and does so again when it is done, so that all of them stay busy until the end. All write into
//! one file, each at its own place.

use std::{
    fs::File,
    sync::{Arc, Mutex},
    time::Duration,
};

use reqwest::{
    Client, RequestBuilder, Response, StatusCode, Url,
    header::{
        ACCEPT_ENCODING, ACCEPT_RANGES, AUTHORIZATION, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE,
        COOKIE, ETAG, HeaderName, IF_RANGE, LAST_MODIFIED, RANGE, REFERER, RETRY_AFTER, USER_AGENT,
    },
};
use serde::{Deserialize, Serialize};
use tokio::{
    task::JoinSet,
    time::{Instant, sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use super::{limit::Limiter, name};
use crate::platform;

/// A connection costs a round trip or more, so smaller pieces are not worth one.
const SMALLEST_PART: u64 = 256 * 1024;

/// Written at once, so that the disk has less to do. A crash loses at most this much for each connection.
const BUFFER: usize = 512 * 1024;

const LONGEST_SILENCE: Duration = Duration::from_secs(30);
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// In a row without a single byte. With the waits between them, a connection that is gone for some minutes comes back.
const TRIES: u32 = 20;

/// For a connection that has others beside it. Many servers allow only a few.
const TRIES_BESIDE_OTHERS: u32 = 2;

/// Without a chosen number a download begins with this many, and gets more for as long as that makes it faster.
const CONNECTIONS_AT_FIRST: usize = 8;

/// Many servers shut out whoever opens more.
pub const MOST_CONNECTIONS: usize = 32;

/// Long enough for new connections to reach their speed.
const GROWTH_STEP: Duration = Duration::from_millis(1500);

/// Twice the connections have to bring at least this much, or they only burden the server.
const WORTH_GROWING: f64 = 1.1;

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
    fn request(&self, client: &Client) -> RequestBuilder {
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

    /// Asks for everything, in a way that shows whether the server can also send parts.
    pub async fn open(&self, client: &Client) -> Result<(Head, Response), Failure> {
        let mut response = send(self.request(client).header(RANGE, "bytes=0-")).await?;
        if response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
            // An empty file has no first byte.
            response = send(self.request(client)).await?;
        }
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
        .build()
}

async fn send(request: RequestBuilder) -> Result<Response, Failure> {
    match timeout(LONGEST_SILENCE * 2, request.send()).await {
        Ok(Ok(response)) => Ok(response),
        Ok(Err(error)) if error.is_builder() || error.is_redirect() => Err(Failure::Final(explain(error))),
        Ok(Err(error)) => Err(Failure::Passing(explain(error), None)),
        Err(_) => Err(Failure::Passing("The server does not answer".into(), None)),
    }
}

/// The innermost reason. The address is left out, because it can hold a secret.
fn explain(error: reqwest::Error) -> String {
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

fn check_status(response: &Response) -> Result<(), Failure> {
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
}

/// What a running transfer shows to the window while it works.
#[derive(Default)]
pub struct Live {
    parts: Mutex<Vec<LivePart>>,
}

/// For the window: where it begins, how far it is, where it ends, and whether a connection works on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub start: u64,
    pub next: u64,
    pub end: u64,
    pub is_active: bool,
}

impl Live {
    pub fn set(&self, parts: &[Part]) {
        let parts = parts.iter().map(|part| LivePart { saved: *part, next: part.written, is_taken: false });
        *self.parts.lock().unwrap() = parts.collect();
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
        });
        stretches.collect()
    }

    pub fn connections(&self) -> usize {
        self.parts.lock().unwrap().iter().filter(|part| part.is_taken).count()
    }

    fn is_complete(&self) -> bool {
        self.parts.lock().unwrap().iter().all(|part| part.saved.written == part.saved.end)
    }

    /// A part that nobody works on, or else the second half of the longest one.
    fn take(&self) -> Option<usize> {
        let mut parts = self.parts.lock().unwrap();
        let is_waiting = |part: &LivePart| !part.is_taken && part.next < part.saved.end;
        if let Some(index) = parts.iter().position(is_waiting) {
            parts[index].is_taken = true;
            return Some(index);
        }
        let longest = parts.iter_mut().filter(|part| part.saved.end != UNKNOWN_END);
        let longest = longest.max_by_key(|part| part.saved.end - part.next)?;
        let left = longest.saved.end - longest.next;
        if left < 2 * SMALLEST_PART {
            return None;
        }
        let middle = longest.next + left / 2;
        let end = std::mem::replace(&mut longest.saved.end, middle);
        parts.push(LivePart {
            saved: Part { start: middle, written: middle, end },
            next: middle,
            is_taken: true,
        });
        Some(parts.len() - 1)
    }

    fn release(&self, index: usize) {
        let part = &mut self.parts.lock().unwrap()[index];
        part.is_taken = false;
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
            None => CONNECTIONS_AT_FIRST,
        };
        let mut grows = transfer.is_resumable && transfer.connections.is_none();
        loop {
            let before = transfer.live.received();
            let mut workers = JoinSet::new();
            for _ in 0..wanted {
                // Taken here, so that the first answer goes to the first part.
                let Some(index) = transfer.live.take() else { break };
                workers.spawn(Arc::clone(&transfer).work(index, first.take()));
            }
            let mut failure = None;
            let (mut measured, mut speed) = ((Instant::now(), before), 0.);
            loop {
                let ended = tokio::select! {
                    ended = workers.join_next() => ended,
                    () = tokio::time::sleep_until(measured.0 + GROWTH_STEP), if grows => {
                        let now = (Instant::now(), transfer.live.received());
                        let new = now.1.saturating_sub(measured.1) as f64 / (now.0 - measured.0).as_secs_f64();
                        // With a speed limit there is nothing to win.
                        grows = new > speed * WORTH_GROWING && wanted < MOST_CONNECTIONS && !transfer.limiter.is_on();
                        (measured, speed) = (now, new);
                        if grows {
                            for _ in 0..wanted {
                                let Some(index) = transfer.live.take() else { break };
                                workers.spawn(Arc::clone(&transfer).work(index, None));
                            }
                            wanted *= 2;
                        }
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
        loop {
            let result = self.fetch(index, first.take()).await;
            self.live.release(index);
            result?;
            match self.is_resumable.then(|| self.live.take()).flatten() {
                Some(next) => index = next,
                None => return Ok(()),
            }
        }
    }

    /// One part, again and again until it is there.
    async fn fetch(&self, index: usize, mut first: Option<Response>) -> Result<(), Failure> {
        let mut failures = 0;
        loop {
            let before = self.live.part(index).saved.written;
            let (text, wait) = match self.try_fetch(index, first.take()).await {
                Err(Failure::Passing(text, wait)) if self.is_resumable => (text, wait),
                result => return result,
            };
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

    async fn try_fetch(&self, index: usize, first: Option<Response>) -> Result<(), Failure> {
        let mut response = match first {
            Some(response) => response,
            None => {
                let part = self.live.part(index);
                if part.next == part.saved.end {
                    return Ok(());
                }
                tokio::select! {
                    () = self.cancel.cancelled() => return Err(Failure::Stopped),
                    response = self.ask(part) => response?,
                }
            }
        };
        let mut buffer = Vec::new();
        let received = self.receive(index, &mut response, &mut buffer).await;
        // Whatever ended it, what arrived is kept.
        self.write(index, &mut buffer).await?;
        received
    }

    async fn ask(&self, part: LivePart) -> Result<Response, Failure> {
        let range = format!("bytes={}-{}", part.next, part.saved.end - 1);
        let mut request = self.source.request(&self.client).header(RANGE, range);
        if let Some(validator) = &self.validator {
            request = request.header(IF_RANGE, validator);
        }
        let response = send(request).await?;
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
        buffer: &mut Vec<u8>,
    ) -> Result<(), Failure> {
        let mut last_write = Instant::now();
        loop {
            let chunk = tokio::select! {
                () = self.cancel.cancelled() => return Err(Failure::Stopped),
                chunk = timeout(LONGEST_SILENCE, response.chunk()) => chunk,
            };
            let chunk = match chunk {
                Ok(Ok(Some(chunk))) => chunk,
                Ok(Ok(None)) => {
                    let part = self.live.part(index);
                    if part.saved.end == UNKNOWN_END {
                        self.live.end_here(index);
                    } else if part.next < part.saved.end {
                        return Err(Failure::Passing("The server ended the transfer too early".into(), None));
                    }
                    return Ok(());
                }
                Ok(Err(error)) => return Err(Failure::Passing(explain(error), None)),
                Err(_) => return Err(Failure::Passing("The server went silent".into(), None)),
            };
            let accepted = self.live.accept(index, chunk.len());
            buffer.extend_from_slice(&chunk[..accepted]);
            if buffer.len() >= BUFFER || last_write.elapsed() >= Duration::from_secs(1) {
                self.write(index, buffer).await?;
                last_write = Instant::now();
            }
            tokio::select! {
                () = self.cancel.cancelled() => return Err(Failure::Stopped),
                () = self.limiter.pay(accepted) => {}
            }
            let part = self.live.part(index);
            if part.next == part.saved.end {
                return Ok(());
            }
        }
    }

    async fn write(&self, index: usize, buffer: &mut Vec<u8>) -> Result<(), Failure> {
        if buffer.is_empty() {
            return Ok(());
        }
        let content = std::mem::take(buffer);
        let bytes = content.len();
        let (file, place) = (Arc::clone(&self.file), self.live.part(index).saved.written);
        let written = tokio::task::spawn_blocking(move || platform::write_at(&file, &content, place)).await;
        match written {
            Ok(Ok(())) => {
                self.live.wrote(index, bytes);
                Ok(())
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
    fn small_and_endless_files_are_not_split() {
        for size in [Some(SMALLEST_PART), None] {
            let live = Live::default();
            live.set(&[whole(size)]);
            assert_eq!(live.take(), Some(0));
            assert_eq!(live.take(), None);
        }
    }
}
