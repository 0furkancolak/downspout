//! The engine against a server on this computer that misbehaves in the ways real ones do.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use downspout::engine::{Engine, Rules, Shown, State, Wish, sha256};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
    runtime::Handle,
};

/// How the server behaves. The defaults are those of a good one.
struct Server {
    content: Mutex<Vec<u8>>,
    tag: Mutex<String>,
    sends_parts: bool,
    /// Says that it sends parts, and then sends everything.
    lies_about_parts: bool,
    says_size: bool,
    /// Sends parts, but does not say of how much.
    hides_whole: bool,
    /// Ends a connection after this many bytes, as often as `breaks` says.
    breaks_after: usize,
    breaks: AtomicUsize,
    /// More at a time get a 503.
    most_connections: usize,
    open: AtomicUsize,
    /// Between pieces of 64 KB.
    pause: Duration,
    needs: Option<&'static str>,
    sent: AtomicU64,
    heads: Mutex<Vec<String>>,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            content: Mutex::default(),
            tag: Mutex::new("\"one\"".into()),
            sends_parts: true,
            lies_about_parts: false,
            says_size: true,
            hides_whole: false,
            breaks_after: usize::MAX,
            breaks: AtomicUsize::new(0),
            most_connections: usize::MAX,
            open: AtomicUsize::new(0),
            pause: Duration::ZERO,
            needs: None,
            sent: AtomicU64::new(0),
            heads: Mutex::default(),
        }
    }
}

/// Bytes that differ everywhere, so that a part at the wrong place shows.
fn content(size: usize) -> Vec<u8> {
    let mut state = 0x9E37_79B9_u32;
    let next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u8
    };
    std::iter::repeat_with(next).take(size).collect()
}

impl Server {
    async fn start(self, size: usize) -> (Arc<Self>, String) {
        *self.content.lock().unwrap() = content(size);
        let server = Arc::new(self);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/files/film.bin", listener.local_addr().unwrap());
        let shared = Arc::clone(&server);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let server = Arc::clone(&shared);
                tokio::spawn(async move {
                    let open = server.open.fetch_add(1, Ordering::SeqCst) + 1;
                    _ = server.answer(stream, open).await;
                    server.open.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        (server, address)
    }

    async fn answer(&self, mut stream: TcpStream, open: usize) -> std::io::Result<()> {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await?);
        }
        let head = String::from_utf8(head).unwrap().to_lowercase();
        self.heads.lock().unwrap().push(head.clone());
        let end =
            |status: &str| format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        if open > self.most_connections {
            return stream.write_all(end("503 Busy").as_bytes()).await;
        }
        if self.needs.is_some_and(|needed| !head.contains(needed)) {
            return stream.write_all(end("403 Forbidden").as_bytes()).await;
        }
        let (content, tag) = (self.content.lock().unwrap().clone(), self.tag.lock().unwrap().clone());
        let value = |name: &str| head.lines().find_map(|line| line.strip_prefix(name)).map(str::trim);
        let range = value("range: bytes=").and_then(|range| range.split_once('-'));
        let range = range.map(|(first, last)| {
            (
                first.parse::<usize>().unwrap(),
                last.parse::<usize>().map_or(content.len(), |last| (last + 1).min(content.len())),
            )
        });
        let fits = value("if-range:").is_none_or(|wanted| wanted == tag);
        let (status, first, last) = match range {
            Some((first, _)) if self.sends_parts && first >= content.len() => {
                return stream.write_all(end("416 Range Not Satisfiable").as_bytes()).await;
            }
            Some((first, last)) if self.sends_parts && fits => ("206 Partial Content", first, last),
            _ => ("200 OK", 0, content.len()),
        };
        let mut answer = format!("HTTP/1.1 {status}\r\nETag: {tag}\r\nConnection: close\r\n");
        if status.starts_with("206") {
            let whole = if self.hides_whole { "*".into() } else { content.len().to_string() };
            answer += &format!("Content-Range: bytes {first}-{}/{whole}\r\n", last - 1);
        }
        if self.lies_about_parts {
            answer += "Accept-Ranges: bytes\r\n";
        }
        if self.says_size {
            answer += &format!("Content-Length: {}\r\n", last - first);
        }
        stream.write_all(format!("{answer}\r\n").as_bytes()).await?;
        let mut sent = 0;
        for piece in content[first..last].chunks(64 * 1024) {
            stream.write_all(piece).await?;
            self.sent.fetch_add(piece.len() as u64, Ordering::SeqCst);
            sent += piece.len();
            let takes_one = |left: usize| left.checked_sub(1);
            if sent >= self.breaks_after
                && self.breaks.try_update(Ordering::SeqCst, Ordering::SeqCst, takes_one).is_ok()
            {
                return Ok(());
            }
            tokio::time::sleep(self.pause).await;
        }
        Ok(())
    }
}

struct Trial {
    folder: PathBuf,
    engine: Engine,
}

impl Trial {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("downspout-{name}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&folder);
        let engine = start(&folder);
        Self { folder, engine }
    }

    fn files(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.folder.join("files")).into_iter().flatten();
        let mut names: Vec<String> =
            files.map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    fn content(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.folder.join("files").join(name)).unwrap()
    }

    fn only(&self) -> Shown {
        self.engine.shown().into_iter().next().unwrap()
    }

    async fn wait(&self, what: &str, is_done: impl Fn(&Shown) -> bool) -> Shown {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let shown = self.only();
            if is_done(&shown) {
                return shown;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}: {shown:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    async fn ended(&self) -> Shown {
        self.wait("the end", |shown| matches!(shown.download.state, State::Finished | State::Failed)).await
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn rules(folder: &Path) -> Rules {
    Rules {
        folder: folder.join("files"),
        sorts_into_folders: false,
        running: 3,
        connections: Some(8),
        rate: 0,
        hours: None,
    }
}

fn start(folder: &Path) -> Engine {
    Engine::start(folder.join("data"), rules(folder), Handle::current()).unwrap()
}

fn wish(url: &str) -> Wish {
    Wish { url: url.into(), ..Wish::default() }
}

const MB: usize = 1024 * 1024;

#[tokio::test(flavor = "multi_thread")]
async fn several_connections_give_one_whole_file() {
    // Slow enough that all still have work when they are counted. Towards the end some have none left.
    let (server, url) = Server { pause: Duration::from_millis(20), ..Server::default() }.start(20 * MB).await;
    let trial = Trial::new("whole");
    // With a question in the address nobody asks for pieces before the size is known, and then all eight share it.
    trial.engine.add(wish(&format!("{url}?key=1"))).unwrap();
    let most = std::cell::Cell::new(0);
    trial
        .wait("the end", |shown| {
            most.set(most.get().max(shown.connections));
            shown.download.state == State::Finished
        })
        .await;
    let ended = trial.only();
    assert_eq!(ended.received, 20 * MB as u64);
    assert_eq!(trial.files(), ["film.bin"]);
    assert!(trial.content("film.bin") == *server.content.lock().unwrap());
    assert_eq!(most.get(), 8);
}

#[tokio::test(flavor = "multi_thread")]
async fn pausing_and_a_new_start_keep_what_is_there() {
    let size = 16 * MB;
    let (server, url) = Server { pause: Duration::from_millis(20), ..Server::default() }.start(size).await;
    let mut trial = Trial::new("pause");
    let id = trial.engine.add(wish(&url)).unwrap();
    trial.wait("some bytes", |shown| shown.received > 4 * MB as u64).await;
    trial.engine.pause(&[id]);
    trial.wait("the pause", |shown| shown.connections == 0 && !trial.engine.is_busy()).await;
    let paused = trial.only();
    assert_eq!(paused.download.state, State::Paused);
    assert!(paused.received > 4 * MB as u64, "{}", paused.received);
    assert_eq!(trial.files(), ["film.bin.part"]);

    trial.engine.resume(&[id]);
    trial.wait("more bytes", |shown| shown.received > 8 * MB as u64).await;
    trial.engine.close().await;
    trial.engine = start(&trial.folder);
    let ended = trial.ended().await;
    assert_eq!(ended.download.error, None);
    assert!(trial.content("film.bin") == *server.content.lock().unwrap());
    // What waited in the sockets is sent twice, the rest is not.
    let sent = server.sent.load(Ordering::SeqCst);
    assert!(sent < size as u64 * 7 / 4, "sent {sent} bytes for {size}");
}

#[tokio::test(flavor = "multi_thread")]
async fn broken_connections_go_on_where_they_were() {
    let server = Server { breaks_after: MB, breaks: AtomicUsize::new(4), ..Server::default() };
    let (server, url) = server.start(12 * MB).await;
    let trial = Trial::new("broken");
    trial.engine.add(wish(&url)).unwrap();
    assert_eq!(trial.ended().await.download.error, None);
    assert!(trial.content("film.bin") == *server.content.lock().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_allows_few_connections_still_gives_the_file() {
    let pause = Duration::from_millis(5);
    let (server, url) = Server { most_connections: 2, pause, ..Server::default() }.start(8 * MB).await;
    let trial = Trial::new("few");
    trial.engine.add(wish(&url)).unwrap();
    assert_eq!(trial.ended().await.download.error, None);
    assert!(trial.content("film.bin") == *server.content.lock().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_piece_is_never_taken_for_the_whole_file() {
    let (server, url) = Server { hides_whole: true, ..Server::default() }.start(9 * MB).await;
    let trial = Trial::new("hidden");
    trial.engine.add(wish(&url)).unwrap();
    assert_eq!(trial.ended().await.download.error, None);
    assert!(trial.content("film.bin") == *server.content.lock().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn servers_without_parts_or_sizes_give_the_file_over_one_connection() {
    for (name, says_size, lies_about_parts, size) in [
        ("plain", true, false, 3 * MB),
        ("endless", false, false, 3 * MB),
        ("liar", true, true, 6 * MB),
        ("empty", true, false, 0),
    ] {
        let server =
            Server { sends_parts: name == "empty", says_size, lies_about_parts, ..Server::default() };
        let (server, url) = server.start(size).await;
        let trial = Trial::new(name);
        trial.engine.add(wish(&url)).unwrap();
        let ended = trial.ended().await;
        assert_eq!(ended.download.error, None, "{name}");
        assert_eq!(ended.download.size, Some(size as u64), "{name}");
        assert_eq!(trial.files(), ["film.bin"], "{name}");
        assert!(trial.content("film.bin") == *server.content.lock().unwrap(), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_changed_is_never_mixed_with_the_old_one() {
    let (server, url) = Server { pause: Duration::from_millis(20), ..Server::default() }.start(8 * MB).await;
    let trial = Trial::new("changed");
    let id = trial.engine.add(wish(&url)).unwrap();
    trial.wait("some bytes", |shown| shown.received > 2 * MB as u64).await;
    trial.engine.pause(&[id]);
    trial.wait("the pause", |_| !trial.engine.is_busy()).await;
    server.content.lock().unwrap().reverse();
    *server.tag.lock().unwrap() = "\"two\"".into();
    trial.engine.resume(&[id]);
    let failed = trial.ended().await.download;
    assert!(failed.error.unwrap().contains("has changed"));
    trial.engine.restart(id);
    assert_eq!(trial.ended().await.download.error, None);
    assert!(trial.content("film.bin") == *server.content.lock().unwrap());
    assert_eq!(trial.files(), ["film.bin"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_checksum_never_gets_the_name_of_the_file() {
    let (server, url) = Server::default().start(MB).await;
    let trial = Trial::new("checksum");
    let source = trial.folder.join("source");
    std::fs::create_dir_all(&trial.folder).unwrap();
    std::fs::write(&source, &*server.content.lock().unwrap()).unwrap();
    let right = sha256(&source).unwrap();
    trial.engine.add(Wish { sha256: Some("0".repeat(64)), ..wish(&url) }).unwrap();
    let failed = trial.ended().await.download;
    assert!(failed.error.unwrap().contains(&right));
    assert_eq!(trial.files(), ["film.bin.part"]);
    trial.engine.remove(&[failed.id], false).unwrap();
    assert!(trial.files().is_empty());
    trial.engine.add(Wish { sha256: Some(right.to_uppercase()), ..wish(&url) }).unwrap();
    assert_eq!(trial.ended().await.download.error, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn files_with_the_same_name_do_not_replace_each_other() {
    let (_, url) = Server::default().start(MB).await;
    let trial = Trial::new("names");
    for number in 0..3 {
        trial.engine.add(wish(&format!("{url}?{number}"))).unwrap();
    }
    trial.wait("all", |_| trial.engine.shown().iter().all(|one| one.download.state == State::Finished)).await;
    assert_eq!(trial.files(), ["film (1).bin", "film (2).bin", "film.bin"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_as_many_run_as_the_rules_allow_and_hours_hold_them_back() {
    let (_, url) = Server { pause: Duration::from_millis(20), ..Server::default() }.start(4 * MB).await;
    let trial = Trial::new("queue");
    let rules = Rules { running: 1, connections: Some(1), ..rules(&trial.folder) };
    trial.engine.set_rules(rules.clone());
    let ids: Vec<u64> =
        (0..3).map(|number| trial.engine.add(wish(&format!("{url}?{number}"))).unwrap()).collect();
    let running =
        || trial.engine.shown().iter().filter(|one| one.download.state == State::Downloading).count();
    assert_eq!(running(), 1);
    // An hour that is over before it began.
    trial.engine.set_rules(Rules { hours: Some((0, 0)), ..rules.clone() });
    assert_eq!(running(), 0);
    trial.wait("nothing to run", |_| !trial.engine.is_busy()).await;
    trial.engine.set_rules(rules);
    assert_eq!(running(), 1);
    trial.engine.pause(&ids);
    assert_eq!(running(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_begins_at_its_time_also_after_a_new_start() {
    let (_, url) = Server::default().start(MB).await;
    let mut trial = Trial::new("time");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let begins = now + 3;
    trial.engine.add(Wish { begins: Some(begins), ..wish(&url) }).unwrap();
    assert_eq!(trial.only().download.state, State::Queued);
    trial.engine.close().await;
    trial.engine = start(&trial.folder);
    assert_eq!(trial.only().download.waits_until(), Some(begins));
    let ended = trial.ended().await;
    assert_eq!(ended.download.state, State::Finished);
    assert!(ended.download.finished.unwrap() >= begins);

    // Whoever does not want to wait begins it now.
    let id = trial.engine.add(Wish { begins: Some(now + 3600), ..wish(&format!("{url}?2")) }).unwrap();
    trial.engine.resume(&[id]);
    trial
        .wait("both", |_| trial.engine.shown().iter().all(|one| one.download.state == State::Finished))
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_is_sent_and_never_written_down() {
    // "me:pass"
    let server = Server { needs: Some("authorization: basic bwu6cgfzcw=="), ..Server::default() };
    let (server, url) = server.start(MB).await;
    let trial = Trial::new("login");
    let with_login = url.replace("http://", "http://me:pass@");
    let given = Wish { cookie: Some("session=hidden".into()), ..wish(&with_login) };
    trial.engine.add(given).unwrap();
    assert_eq!(trial.ended().await.download.error, None);
    assert!(server.heads.lock().unwrap().iter().all(|head| head.contains("cookie: session=hidden")));
    trial.engine.close().await;
    let list = std::fs::read_to_string(trial.folder.join("data/downloads.json")).unwrap();
    assert!(list.contains("film.bin") && !list.contains("pass@") && !list.contains("hidden"));

    let trial = Trial::new("no-login");
    trial.engine.add(wish(&url)).unwrap();
    assert!(trial.ended().await.download.error.unwrap().contains("refuses access (403)"));
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_running_download_leaves_nothing_behind() {
    let (_, url) = Server { pause: Duration::from_millis(20), ..Server::default() }.start(8 * MB).await;
    let trial = Trial::new("remove");
    let id = trial.engine.add(wish(&url)).unwrap();
    trial.wait("some bytes", |shown| shown.received > MB as u64).await;
    trial.engine.remove(&[id], false).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !trial.files().is_empty() {
        assert!(Instant::now() < deadline, "{:?}", trial.files());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(trial.engine.shown().is_empty());
}

/// Otherwise a long download finds the disk full at its end.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn the_place_for_the_whole_file_is_taken_first_and_given_back() {
    let server = Server { pause: Duration::from_millis(20), ..Server::default() };
    let (_server, url) = server.start(40 * MB).await;
    let trial = Trial::new("place");
    let id = trial.engine.add(wish(&url)).unwrap();
    let shown = trial.wait("the first bytes", |shown| shown.received > 0).await;
    assert!(shown.received < 20 * MB as u64);
    let partial = trial.folder.join("files/film.bin.part");
    assert!(downspout::platform::allocated(&partial).unwrap() >= 40 * MB as u64);
    trial.engine.remove(&[id], false).unwrap();
    while partial.exists() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// `DOWNSPOUT_SMALL_DISK` is a folder on a disk with about 300 MB.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a small disk"]
async fn a_small_disk_takes_what_fits_and_says_so_before_it_begins() {
    let disk = PathBuf::from(std::env::var("DOWNSPOUT_SMALL_DISK").unwrap());
    let server = Server { pause: Duration::from_millis(20), ..Server::default() };
    let (_server, url) = server.start(120 * MB).await;
    let trial = Trial::new("small");
    let on_disk = |url: &str| Wish { folder: Some(disk.clone()), ..wish(url) };
    let first = trial.engine.add(on_disk(&url)).unwrap();
    trial.wait("the first bytes", |shown| shown.received > 0).await;
    // Hardly anything of the first is here, and still there is no room for a second one.
    let second = trial.engine.add(on_disk(&format!("{url}?again"))).unwrap();
    let find = |id| trial.engine.shown().into_iter().find(|shown| shown.download.id == id).unwrap();
    let until = async |id, state| {
        let begin = std::time::Instant::now();
        while find(id).download.state != state {
            assert!(
                begin.elapsed() < Duration::from_secs(20),
                "{state:?} {:?}",
                trial
                    .engine
                    .shown()
                    .iter()
                    .map(|s| (s.download.id, s.download.state, s.download.error.clone()))
                    .collect::<Vec<_>>()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    until(second, State::Failed).await;
    let error = find(second).download.error.unwrap();
    assert!(error.starts_with("The file needs 125.8 MB, and the disk has"), "{error}");
    assert_ne!(find(first).download.state, State::Failed);
    trial.engine.remove(&[first], false).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    trial.engine.resume(&[second]);
    until(second, State::Finished).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_speed_limit_holds_for_all_connections_together() {
    let (_, url) = Server::default().start(2 * MB).await;
    let trial = Trial::new("limit");
    trial.engine.set_rules(Rules { rate: 2 * MB as u64, ..rules(&trial.folder) });
    let start = Instant::now();
    trial.engine.add(wish(&url)).unwrap();
    assert_eq!(trial.ended().await.download.error, None);
    let took = start.elapsed();
    assert!((800..2_500).contains(&took.as_millis()), "{took:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_list_is_put_aside_and_not_overwritten() {
    let folder = std::env::temp_dir().join(format!("downspout-damaged-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("data")).unwrap();
    std::fs::write(folder.join("data/downloads.json"), "[{ half").unwrap();
    let engine = start(&folder);
    assert!(engine.problem().unwrap().contains("damaged"));
    assert_eq!(std::fs::read_to_string(folder.join("data/downloads.broken.json")).unwrap(), "[{ half");
    std::fs::remove_dir_all(folder).unwrap();
}

/// The window that owned the engine is gone, but the download still ends and must not be loaded again next time.
#[tokio::test(flavor = "multi_thread")]
async fn a_finished_download_is_written_down_even_without_the_engine() {
    let (_server, url) = Server { pause: Duration::from_millis(20), ..Server::default() }.start(4 * MB).await;
    let folder = std::env::temp_dir().join(format!("downspout-alone-{}", std::process::id()));
    let engine = start(&folder);
    engine.add(wish(&url)).unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;
    drop(engine);
    let deadline = Instant::now() + Duration::from_secs(20);
    let list = folder.join("data/downloads.json");
    while !std::fs::read_to_string(&list).unwrap_or_default().contains("Finished") {
        assert!(Instant::now() < deadline, "never written down");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(folder.join("files/film.bin").exists());
    std::fs::remove_dir_all(&folder).unwrap();
}
