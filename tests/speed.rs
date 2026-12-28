//! How fast a download is: over many connections against one, and against a plain copy of the same bytes. The numbers
//! are printed, and the limits are loose, because a busy computer must not make the test fail.
//!
//! `cargo test --release --test speed -- --nocapture --test-threads=1` shows the table.
//! `DOWNSPOUT_SPEED_URL=https://… cargo test --release --test speed -- --ignored --nocapture` measures a real server,
//! and `DOWNSPOUT_SPEED_CONNECTIONS="1 automatic"` chooses what it compares.

use std::{
    io::Write as _,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use downspout::engine::{Engine, Rules, State, Wish};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
    runtime::Handle,
};

const MB: usize = 1_000_000;

/// Sends `size` bytes, or the asked part. Each connection gets `rate` bytes a second, or as many as it can take.
async fn serve(size: usize, rate: Option<usize>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/speed.bin", listener.local_addr().unwrap());
    let block: Arc<[u8]> = (0..64 * 1024).map(|index: usize| index as u8).collect();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(answer(stream, size, rate, Arc::clone(&block)));
        }
    });
    url
}

async fn answer(
    mut stream: TcpStream,
    size: usize,
    rate: Option<usize>,
    block: Arc<[u8]>,
) -> std::io::Result<()> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await?);
    }
    let head = String::from_utf8_lossy(&head).to_lowercase();
    let range = head.lines().find_map(|line| line.strip_prefix("range: bytes=")?.trim().split_once('-'));
    let (first, last) = range.map_or((0, size), |(first, last)| {
        (first.parse().unwrap(), last.parse::<usize>().map_or(size, |last| last + 1))
    });
    let answer = format!(
        "HTTP/1.1 206 Partial Content\r\nETag: \"speed\"\r\nConnection: close\r\nContent-Length: {}\r\n\
         Content-Range: bytes {first}-{}/{size}\r\n\r\n",
        last - first,
        last - 1,
    );
    stream.write_all(answer.as_bytes()).await?;
    let (mut at, begin) = (first, Instant::now());
    while at < last {
        let offset = at % block.len();
        let count = (block.len() - offset).min(last - at);
        stream.write_all(&block[offset..offset + count]).await?;
        at += count;
        if let Some(rate) = rate {
            let due = Duration::from_secs_f64((at - first) as f64 / rate as f64);
            tokio::time::sleep_until((begin + due).into()).await;
        }
    }
    Ok(())
}

struct Measured {
    bytes: u64,
    time: Duration,
}

impl Measured {
    fn megabytes_a_second(&self) -> f64 {
        self.bytes as f64 / MB as f64 / self.time.as_secs_f64()
    }

    fn print(&self, name: &str) {
        println!(
            "{name:<44} {:>8.1} MB in {:>6.2} s   {:>8.1} MB/s",
            self.bytes as f64 / MB as f64,
            self.time.as_secs_f64(),
            self.megabytes_a_second()
        );
    }
}

fn folder(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("downspout-speed-{name}-{}", std::process::id()))
}

/// From the click to the finished file with its name.
async fn download(name: &str, url: &str, connections: Option<usize>, patience: Duration) -> Measured {
    let folder = folder(name);
    let rules = Rules {
        folder: folder.join("files"),
        sorts_into_folders: false,
        running: 1,
        connections,
        rate: 0,
        hours: None,
    };
    let engine = Engine::start(folder.join("data"), rules, Handle::current()).unwrap();
    let mut changes = engine.changes();
    let begin = Instant::now();
    engine.add(Wish { url: url.into(), ..Wish::default() }).unwrap();
    let done = loop {
        let shown = engine.shown().remove(0).download;
        assert_ne!(shown.state, State::Failed, "{:?}", shown.error);
        if shown.state == State::Finished {
            break shown;
        }
        let left = patience.saturating_sub(begin.elapsed());
        tokio::time::timeout(left, changes.changed()).await.expect("the download takes too long").unwrap();
    };
    let time = begin.elapsed();
    let bytes = std::fs::metadata(done.file().unwrap()).unwrap().len();
    engine.close().await;
    std::fs::remove_dir_all(&folder).unwrap();
    Measured { bytes, time }
}

/// Reads the answer and throws it away: as fast as this computer and the test server can be.
async fn plain(url: &str) -> Measured {
    let address = url.strip_prefix("http://").unwrap().split('/').next().unwrap();
    let begin = Instant::now();
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(b"GET /speed.bin HTTP/1.1\r\n\r\n").await.unwrap();
    let mut buffer = vec![0; 256 * 1024];
    let mut bytes = 0;
    loop {
        match stream.read(&mut buffer).await.unwrap() {
            0 => return Measured { bytes, time: begin.elapsed() },
            count => bytes += count as u64,
        }
    }
}

/// Writes as many bytes and waits until they are on the disk, as the engine does: as fast as this disk can be.
fn disk(size: usize) -> Measured {
    let folder = folder("disk");
    std::fs::create_dir_all(&folder).unwrap();
    let block: Vec<u8> = (0..512 * 1024).map(|index: usize| index as u8).collect();
    let begin = Instant::now();
    let mut file = std::fs::File::create(folder.join("speed.bin")).unwrap();
    let mut left = size;
    while left > 0 {
        let count = left.min(block.len());
        file.write_all(&block[..count]).unwrap();
        left -= count;
    }
    file.sync_all().unwrap();
    let time = begin.elapsed();
    drop(file);
    std::fs::remove_dir_all(&folder).unwrap();
    Measured { bytes: size as u64, time }
}

/// The reason for a download manager: many servers give each connection only so much.
#[tokio::test(flavor = "multi_thread")]
async fn eight_connections_are_much_faster_when_the_server_limits_each_one() {
    let url = serve(16 * MB, Some(4 * MB)).await;
    let one = download("limited-1", &url, Some(1), Duration::from_secs(60)).await;
    let eight = download("limited-8", &url, Some(8), Duration::from_secs(60)).await;
    one.print("4 MB/s for each connection, 1 connection");
    eight.print("4 MB/s for each connection, 8 connections");
    let gain = eight.megabytes_a_second() / one.megabytes_a_second();
    println!("{gain:.1} times as fast");
    assert!(gain > 4., "only {gain:.1} times as fast");
}

/// The engine itself must not be what is slow. Even without optimization it keeps up with a gigabit line,
/// or with half of what the disk can do where that is less.
#[tokio::test(flavor = "multi_thread")]
async fn the_engine_keeps_up_with_a_fast_line() {
    let url = serve(400 * MB, None).await;
    plain(&url).await.print("No limit, thrown away");
    let before = disk(400 * MB);
    let one = download("fast-1", &url, Some(1), Duration::from_secs(60)).await;
    let eight = download("fast-8", &url, Some(8), Duration::from_secs(60)).await;
    let after = disk(400 * MB);
    before.print("The disk alone, before");
    after.print("The disk alone, after");
    // The disk of a rented computer changes its speed from one moment to the next.
    let disk = before.megabytes_a_second().min(after.megabytes_a_second());
    let wanted = (disk / 2.).min(125.);
    one.print("No limit, written to the disk, 1 connection");
    eight.print("No limit, written to the disk, 8 connections");
    for measured in [one, eight] {
        assert_eq!(measured.bytes, 400 * MB as u64);
        assert!(measured.megabytes_a_second() > wanted, "slower than {wanted:.0} MB/s");
    }
}

/// Without a chosen number it finds out by itself that this server gives more to more connections.
#[tokio::test(flavor = "multi_thread")]
async fn automatic_connections_grow_while_that_helps() {
    let url = serve(120 * MB, Some(MB)).await;
    let eight = download("grow-8", &url, Some(8), Duration::from_secs(60)).await;
    let automatic = download("grow", &url, None, Duration::from_secs(60)).await;
    eight.print("1 MB/s for each connection, 8 connections");
    automatic.print("1 MB/s for each connection, automatic");
    assert!(automatic.time.as_secs_f64() < eight.time.as_secs_f64() * 0.7);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the internet and DOWNSPOUT_SPEED_URL"]
async fn a_real_server() {
    let url = std::env::var("DOWNSPOUT_SPEED_URL").expect("DOWNSPOUT_SPEED_URL is not set");
    let wanted = std::env::var("DOWNSPOUT_SPEED_CONNECTIONS").unwrap_or("1 8 16 32 automatic".into());
    for connections in wanted.split_whitespace().map(|count| count.parse().ok()) {
        let measured = download("real", &url, connections, Duration::from_secs(300)).await;
        measured.print(&connections.map_or("Automatic".into(), |count| format!("{count} connections")));
    }
}
