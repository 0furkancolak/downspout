//! How fast a download is: over many connections against one, and against a plain copy of the same bytes. The numbers
//! are printed, and the limits are loose, because a busy computer must not make the test fail.
//!
//! `cargo test --release --test speed -- --nocapture --test-threads=1` shows the table.
//! `DOWNSPOUT_SPEED_URL=https://… cargo test --release --test speed -- --ignored --nocapture` measures a real server,
//! and `DOWNSPOUT_SPEED_CONNECTIONS="1 automatic"` chooses what it compares. `DOWNSPOUT_SPEED_SHA256` also checks the
//! file, and `DOWNSPOUT_SPEED_TRACE=1` shows how it goes.

use std::{
    io::Write as _,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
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
    serve_each(size, move |_| rate).await
}

/// The same, with a rate for the first connection, the second and so on. A rate of zero falls silent.
async fn serve_each(size: usize, rate: impl Fn(usize) -> Option<usize> + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/speed.bin", listener.local_addr().unwrap());
    let block: Arc<[u8]> = (0..64 * 1024).map(|index: usize| index as u8).collect();
    tokio::spawn(async move {
        for number in 0.. {
            let Ok((stream, _)) = listener.accept().await else { break };
            tokio::spawn(answer(stream, size, rate(number), Arc::clone(&block)));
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
            if rate == 0 {
                std::future::pending::<()>().await;
            }
            let due = Duration::from_secs_f64((at - first) as f64 / rate as f64);
            tokio::time::sleep_until((begin + due).into()).await;
        }
    }
    Ok(())
}

/// A server far away, as TCP and encryption make it: a greeting takes three round trips and a question one more, a new
/// connection doubles its speed with every round trip until it has `each`, and all together share `line`.
#[derive(Clone, Copy)]
struct Far {
    size: usize,
    trip: Duration,
    each: usize,
    line: usize,
}

impl Far {
    async fn serve(self) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/far.bin", listener.local_addr().unwrap());
        let (line, connections) = (Arc::new(Mutex::new(Instant::now())), Arc::new(AtomicUsize::new(0)));
        let count = Arc::clone(&connections);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                count.fetch_add(1, Ordering::Relaxed);
                tokio::spawn(self.answer(stream, Arc::clone(&line)));
            }
        });
        (url, connections)
    }

    async fn answer(self, mut stream: TcpStream, line: Arc<Mutex<Instant>>) -> std::io::Result<()> {
        let block = vec![7; 64 * 1024];
        let mut window = 14_000.;
        tokio::time::sleep(self.trip * 3).await;
        loop {
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(stream.read_u8().await?);
            }
            tokio::time::sleep(self.trip).await;
            let head = String::from_utf8_lossy(&head).to_lowercase();
            let range =
                head.lines().find_map(|line| line.strip_prefix("range: bytes=")?.trim().split_once('-'));
            let (first, last) = range.unwrap();
            let first: usize = first.parse().unwrap();
            let last = last.parse::<usize>().map_or(self.size, |last| last + 1);
            let answer = format!(
                "HTTP/1.1 206 Partial Content\r\nETag: \"far\"\r\nContent-Length: {}\r\n\
                 Content-Range: bytes {first}-{}/{}\r\n\r\n",
                last - first,
                last - 1,
                self.size,
            );
            stream.write_all(answer.as_bytes()).await?;
            let (mut at, mut due, mut round) = (first, Instant::now(), 0);
            while at < last {
                let count = block.len().min(last - at);
                let rate = f64::min(window / self.trip.as_secs_f64(), self.each as f64);
                due += Duration::from_secs_f64(count as f64 / rate);
                let turn = {
                    let mut free = line.lock().unwrap();
                    *free = (*free).max(Instant::now())
                        + Duration::from_secs_f64(count as f64 / self.line as f64);
                    *free
                };
                due = due.max(turn);
                tokio::time::sleep_until(due.into()).await;
                stream.write_all(&block[..count]).await?;
                (at, round) = (at + count, round + count);
                if round as f64 >= window {
                    window = (window * 2.).min(self.each as f64 * self.trip.as_secs_f64());
                    round = 0;
                }
            }
        }
    }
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
    let sha256 = std::env::var("DOWNSPOUT_SPEED_SHA256").ok();
    engine.add(Wish { url: url.into(), sha256, ..Wish::default() }).unwrap();
    let done = loop {
        let shown = engine.shown().remove(0);
        if std::env::var_os("DOWNSPOUT_SPEED_TRACE").is_some() {
            let working = shown.stretches.iter().filter(|stretch| stretch.is_active).count();
            println!(
                "{:>6.2} s {:>7.1} MB {working:>3} connections",
                begin.elapsed().as_secs_f64(),
                shown.received as f64 / MB as f64
            );
        }
        let shown = shown.download;
        assert_ne!(shown.state, State::Failed, "{:?}", shown.error);
        if shown.state == State::Finished {
            break shown;
        }
        let left = patience.saturating_sub(begin.elapsed());
        tokio::time::timeout(left, changes.changed()).await.expect("the download takes too long").unwrap();
    };
    let time = begin.elapsed();
    let file = done.file().unwrap();
    let bytes = std::fs::metadata(&file).unwrap().len();
    if std::env::var_os("DOWNSPOUT_SPEED_DISK").is_some() {
        // The file can be used before that. The system still writes what it has in memory.
        let begin = Instant::now();
        std::fs::OpenOptions::new().write(true).open(&file).unwrap().sync_all().unwrap();
        println!("then {:.1} s until the disk is done", begin.elapsed().as_secs_f64());
    }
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

/// One bad connection of eight must not hold up a file that the others could have brought long ago.
#[tokio::test(flavor = "multi_thread")]
async fn a_lame_or_silent_connection_does_not_hold_up_the_rest() {
    for (name, bad) in [("lame", 20_000), ("silent", 0)] {
        let rate = move |number| Some(if number == 3 { bad } else { 2 * MB });
        let url = serve_each(64 * MB, rate).await;
        let measured = download(name, &url, Some(8), Duration::from_secs(60)).await;
        measured.print(&format!("2 MB/s for each connection, one is {name}"));
        assert!(measured.time < Duration::from_secs(9), "it took {:?}", measured.time);
    }
}

/// Getting up to speed and coming to an end take time. A good engine loses little of what the line can do with them.
#[tokio::test(flavor = "multi_thread")]
async fn a_far_server_is_used_well() {
    for (name, megabytes, trip, each, line) in [
        ("Home, 25 MB/s, 40 ms", 100, 40, 6, 25),
        ("Fibre, 125 MB/s, 40 ms", 400, 40, 12, 125),
        ("Far away, 60 MB/s, 200 ms", 300, 200, 4, 60),
        ("Data centre, 400 MB/s, 80 ms", 1200, 80, 20, 400),
    ] {
        let trip = Duration::from_millis(trip);
        let far = Far { size: megabytes * MB, trip, each: each * MB, line: line * MB };
        let (url, connections) = far.serve().await;
        let measured = download("far", &url, None, Duration::from_secs(60)).await;
        measured.print(name);
        let used = measured.megabytes_a_second() / line as f64;
        let connections = connections.load(Ordering::Relaxed);
        println!("{:.0} % of the line, {connections} connections made", used * 100.);
        // Each new one costs a greeting and has to get up to speed. There were 97 once.
        assert!(connections < 60, "{connections} connections made");
    }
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
