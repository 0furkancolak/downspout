//! The library as another program uses it, against a server that misbehaves when it is told to.

use std::{
    fs,
    io::{Read as _, Write as _},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use nafru_downspout::{Download, Error, sha256};

const SIZE: usize = 20_000_000;

#[derive(Clone)]
struct Site {
    content: Arc<Vec<u8>>,
    tag: Option<&'static str>,
    sends_parts: bool,
    /// Each connection waits after every 64 KB.
    is_slow: bool,
    /// So many questions get no file.
    refusals: usize,
    /// So many connections at the same time. The others are refused.
    room: usize,
    sent: usize,
    heads: Vec<String>,
}

struct Trial {
    folder: PathBuf,
    url: String,
    site: Arc<Mutex<Site>>,
}

impl Drop for Trial {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.folder);
    }
}

fn content(seed: usize) -> Arc<Vec<u8>> {
    Arc::new((0..SIZE).map(|place| (place * seed % 251) as u8).collect())
}

fn start(test: &str) -> Trial {
    let folder = std::env::temp_dir().join(format!("nafru-downspout-{test}-{}", std::process::id()));
    _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/files/data.bin?key=secret", listener.local_addr().unwrap());
    let site = Arc::new(Mutex::new(Site {
        content: content(7),
        tag: Some("\"one\""),
        sends_parts: true,
        is_slow: false,
        refusals: 0,
        room: usize::MAX,
        sent: 0,
        heads: Vec::new(),
    }));
    let shared = Arc::clone(&site);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let site = Arc::clone(&shared);
            std::thread::spawn(move || _ = answer(stream, &site));
        }
    });
    Trial { folder, url, site }
}

fn answer(mut stream: TcpStream, shared: &Mutex<Site>) -> std::io::Result<()> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte)?;
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap().to_lowercase();
    let site = {
        let mut site = shared.lock().unwrap();
        site.heads.push(head.clone());
        if site.refusals > 0 {
            site.refusals -= 1;
            return stream.write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        if site.room == 0 {
            return stream.write_all(b"HTTP/1.1 403 Full\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        site.room -= 1;
        site.clone()
    };
    let result = send(stream, &head, &site, shared);
    shared.lock().unwrap().room += 1;
    result
}

fn send(mut stream: TcpStream, head: &str, site: &Site, shared: &Mutex<Site>) -> std::io::Result<()> {
    let range = head.lines().find_map(|line| line.strip_prefix("range: bytes=")?.split_once('-'));
    let same = head.lines().find_map(|line| line.strip_prefix("if-range: "));
    let is_same = same.is_none_or(|tag| Some(tag) == site.tag);
    let (status, first, last) = match range.filter(|_| site.sends_parts && is_same) {
        Some((first, last)) => {
            ("206 Partial", first.parse().unwrap(), last.parse().unwrap_or(SIZE - 1).min(SIZE - 1))
        }
        None => ("200 OK", 0, SIZE - 1),
    };
    let tag = site.tag.map(|tag| format!("ETag: {tag}\r\n")).unwrap_or_default();
    let range = if status.starts_with("206") {
        format!("Content-Range: bytes {first}-{last}/{SIZE}\r\n")
    } else {
        String::new()
    };
    if first >= SIZE {
        return stream.write_all(b"HTTP/1.1 416 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    let length = last + 1 - first;
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {length}\r\n{tag}{range}Connection: close\r\n\
         Content-Disposition: attachment; filename=\"../real name.bin\"\r\n\r\n"
    )?;
    for block in site.content[first..=last].chunks(64 * 1024) {
        stream.write_all(block)?;
        shared.lock().unwrap().sent += block.len();
        if shared.lock().unwrap().is_slow {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(())
}

impl Trial {
    fn file(&self) -> PathBuf {
        self.folder.join("new folder/file.bin")
    }

    fn download(&self) -> Download {
        Download::new(&self.url).to_file(self.file())
    }

    fn names(&self, folder: &Path) -> Vec<String> {
        let names = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name());
        let mut names: Vec<_> = names.map(|name| name.into_string().unwrap()).collect();
        names.sort();
        names
    }

    /// Stops a slow download on its way.
    fn begin(&self) {
        self.site.lock().unwrap().is_slow = true;
        let running = self.download().connections(4).start().unwrap();
        while running.progress().received < SIZE as u64 / 4 {
            assert_eq!(running.wait_timeout(Duration::from_millis(20)), None);
        }
        let progress = running.progress();
        assert!(progress.size == Some(SIZE as u64) && progress.speed > 0, "{progress:?}");
        assert!((1..=4).contains(&progress.connections), "{progress:?}");
        running.stop();
        assert_eq!(running.wait(), Err(Error::Stopped));
        assert!(!self.file().exists());
        let mut site = self.site.lock().unwrap();
        (site.is_slow, site.sent) = (false, 0);
    }
}

#[test]
fn a_file_is_whole_and_replaces_the_old_one() {
    let trial = start("whole");
    assert_eq!(trial.download().run_blocking().as_ref(), Ok(&trial.file()));
    fs::write(trial.file(), "old").unwrap();
    let sum = {
        let site = trial.site.lock().unwrap();
        fs::write(trial.folder.join("sum"), &*site.content).unwrap();
        sha256(&trial.folder.join("sum")).unwrap()
    };
    let download = trial.download().sha256(sum.to_uppercase()).header("X-Test", "yes");
    download.header("User-Agent", "mine").run_blocking().unwrap();
    assert!(fs::read(trial.file()).unwrap() == *content(7));
    assert_eq!(trial.names(trial.file().parent().unwrap()), ["file.bin"]);
    let last = trial.site.lock().unwrap().heads.last().unwrap().clone();
    assert!(last.contains("x-test: yes") && last.contains("user-agent: mine"), "{last}");
}

#[test]
fn a_folder_gets_the_name_of_the_server_and_nothing_is_replaced() {
    let trial = start("folder");
    let folder = trial.folder.join("all");
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    for _ in 0..2 {
        let file = runtime.block_on(Download::new(&trial.url).to_folder(&folder).run()).unwrap();
        assert!(fs::read(file).unwrap() == *content(7));
    }
    assert_eq!(trial.names(&folder), ["real name (1).bin", "real name.bin"]);
}

#[test]
fn a_stopped_download_goes_on() {
    let trial = start("goes-on");
    trial.begin();
    let note = fs::read_to_string(trial.file().with_file_name("file.bin.part.json")).unwrap();
    assert!(!note.contains("secret") && !note.contains("127.0.0.1"), "{note}");
    trial.download().run_blocking().unwrap();
    assert!(fs::read(trial.file()).unwrap() == *content(7));
    let (requests, sent) = {
        let site = trial.site.lock().unwrap();
        (site.heads.clone(), site.sent)
    };
    assert!(sent < SIZE, "everything came again: {sent}");
    assert!(requests.iter().any(|head| head.contains("if-range: \"one\"")));
    // The first question of the second try is only whether the file is still the same.
    let looks = requests.iter().filter(|head| head.lines().any(|line| line.trim() == "range: bytes=0-0"));
    assert_eq!(looks.count(), 1);
    assert_eq!(trial.names(trial.file().parent().unwrap()), ["file.bin"]);
}

#[test]
fn a_changed_file_begins_anew() {
    let trial = start("changed");
    trial.begin();
    {
        let mut site = trial.site.lock().unwrap();
        (site.tag, site.content) = (Some("\"two\""), content(11));
    }
    trial.download().run_blocking().unwrap();
    assert!(fs::read(trial.file()).unwrap() == *content(11));
}

#[test]
fn without_a_version_nothing_is_continued() {
    let trial = start("no-version");
    trial.site.lock().unwrap().tag = None;
    trial.begin();
    assert_eq!(trial.names(trial.file().parent().unwrap()), [""; 0]);
    trial.site.lock().unwrap().content = content(11);
    trial.download().run_blocking().unwrap();
    assert!(fs::read(trial.file()).unwrap() == *content(11));
}

#[test]
fn a_server_without_parts_and_a_busy_one_work_too() {
    let trial = start("no-parts");
    {
        let mut site = trial.site.lock().unwrap();
        (site.sends_parts, site.refusals) = (false, 1);
    }
    trial.download().run_blocking().unwrap();
    assert!(fs::read(trial.file()).unwrap() == *content(7));
}

#[test]
fn a_wrong_file_is_not_kept() {
    let trial = start("wrong");
    let result = trial.download().sha256("0".repeat(64)).run_blocking();
    assert!(matches!(result, Err(Error::Checksum { .. })), "{result:?}");
    assert_eq!(trial.names(trial.file().parent().unwrap()), [""; 0]);
}

#[test]
fn what_belongs_to_others_is_left_alone() {
    let trial = start("others");
    let partial = trial.file().with_file_name("file.bin.part");
    fs::create_dir_all(partial.parent().unwrap()).unwrap();
    fs::write(&partial, "mine").unwrap();
    assert!(matches!(trial.download().run_blocking(), Err(Error::Failed(_))));
    assert_eq!(fs::read(&partial).unwrap(), b"mine");
    fs::remove_file(&partial).unwrap();

    // Two at the same time, for the same file.
    trial.site.lock().unwrap().is_slow = true;
    let first = trial.download().start().unwrap();
    while first.progress().received == 0 {
        assert_eq!(first.wait_timeout(Duration::from_millis(20)), None);
    }
    assert!(matches!(trial.download().run_blocking(), Err(Error::Failed(_))));
    trial.site.lock().unwrap().is_slow = false;
    first.wait().unwrap();
    assert!(fs::read(trial.file()).unwrap() == *content(7));
}

#[test]
fn nonsense_is_refused_before_anything_happens() {
    let address = "https://example.com/a";
    for download in [
        Download::new("no address"),
        Download::new("file:///etc/passwd"),
        Download::new(address).connections(0),
        Download::new(address).connections(33),
        Download::new(address).sha256("abc"),
        Download::new(address).to_file("/"),
        Download::new(address).header("Range", "bytes=0-1"),
        Download::new(address).header("X-A", "a\r\nB: c"),
    ] {
        let result = download.start().map(|_| ());
        assert!(matches!(result, Err(Error::Invalid(_))), "{result:?}");
    }
}

/// An address that looks like a large file is asked for several pieces at once.
fn early(trial: &Trial) -> Download {
    Download::new(trial.url.split('?').next().unwrap()).to_file(trial.file())
}

#[test]
fn what_looks_large_begins_with_several_connections() {
    let trial = start("early");
    early(&trial).run_blocking().unwrap();
    assert!(fs::read(trial.file()).unwrap() == *content(7));
    let heads = trial.site.lock().unwrap().heads.clone();
    for range in ["bytes=0-8388607", "bytes=8388608-16777215", "bytes=16777216-25165823"] {
        assert!(heads.iter().any(|head| head.contains(range)), "{range}");
    }
    // One connection is one connection.
    trial.site.lock().unwrap().heads.clear();
    early(&trial).connections(1).run_blocking().unwrap();
    assert_eq!(trial.site.lock().unwrap().heads.len(), 1);
}

#[test]
fn early_pieces_do_no_harm_where_they_are_not_wanted() {
    let trial = start("early-harm");
    trial.site.lock().unwrap().sends_parts = false;
    early(&trial).run_blocking().unwrap();
    assert!(fs::read(trial.file()).unwrap() == *content(7));
}

#[test]
fn a_server_that_refuses_more_connections_still_gives_the_file() {
    for room in [1, 3] {
        let trial = start(&format!("room-{room}"));
        trial.site.lock().unwrap().room = room;
        for download in [early(&trial), trial.download(), trial.download().connections(8)] {
            assert_eq!(download.run_blocking().as_ref(), Ok(&trial.file()), "room for {room}");
            assert!(fs::read(trial.file()).unwrap() == *content(7));
            assert!(trial.site.lock().unwrap().heads.len() < 60);
            trial.site.lock().unwrap().heads.clear();
        }
    }
}
