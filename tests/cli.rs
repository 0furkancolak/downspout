//! The program as a script or another program calls it, without a window and without a screen.

use std::{
    io::{Read as _, Write as _},
    net::TcpListener,
    path::PathBuf,
    process::{Command, Output},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use downspout::{
    inbox::{self, Letter},
    remote,
};
use serde_json::Value;

const SIZE: usize = 3_000_000;

fn content() -> Vec<u8> {
    (0..SIZE).map(|place| (place * 7 % 251) as u8).collect()
}

struct Trial {
    folder: PathBuf,
    site: String,
    is_slow: Arc<AtomicBool>,
}

impl Drop for Trial {
    fn drop(&mut self) {
        // The program in the background ends by itself. Until then it has files open.
        let begin = Instant::now();
        while inbox::lock(&self.data()).is_ok_and(|lock| lock.is_none()) && begin.elapsed().as_secs() < 15 {
            std::thread::sleep(Duration::from_millis(50));
        }
        _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Sends parts, and `/missing` is not there.
fn start(test: &str) -> Trial {
    let folder = std::env::temp_dir().join(format!("downspout-cli-{test}-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("data")).unwrap();
    let settings = format!("{{\"folder\": {:?}}}", folder.join("files"));
    std::fs::write(folder.join("data/settings.json"), settings).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let is_slow = Arc::new(AtomicBool::new(false));
    let slow = Arc::clone(&is_slow);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let slow = Arc::clone(&slow);
            std::thread::spawn(move || {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    if stream.read(&mut byte).unwrap_or(0) == 0 {
                        return;
                    }
                    head.push(byte[0]);
                }
                let head = String::from_utf8(head).unwrap().to_lowercase();
                if head.starts_with("get /missing") {
                    _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    return;
                }
                let range = head.split_once("range: bytes=").map(|(_, rest)| rest.lines().next().unwrap());
                let (first, last) = range.and_then(|range| range.split_once('-')).unwrap_or(("0", ""));
                let first: usize = first.trim().parse().unwrap();
                let last = last.trim().parse().unwrap_or(SIZE - 1).min(SIZE - 1);
                if first >= SIZE {
                    let answer = b"HTTP/1.1 416 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    _ = stream.write_all(answer);
                    return;
                }
                let answer = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {first}-{last}/{SIZE}\r\n\
                     Content-Length: {}\r\nETag: \"a\"\r\nConnection: close\r\n\r\n",
                    last - first + 1
                );
                _ = stream.write_all(answer.as_bytes());
                for piece in content()[first..=last].chunks(16_000) {
                    if stream.write_all(piece).is_err() {
                        return;
                    }
                    if slow.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            });
        }
    });
    Trial { folder, site, is_slow }
}

impl Trial {
    fn data(&self) -> PathBuf {
        self.folder.join("data")
    }

    fn run(&self, arguments: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_downspout"));
        command.args(arguments).current_dir(&self.folder).env("DOWNSPOUT_DATA_DIR", self.data());
        // No screen, and no way around this computer.
        command.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY").env("NO_PROXY", "127.0.0.1");
        command.output().unwrap()
    }

    /// The code at the end and what was printed as JSON.
    fn ask(&self, arguments: &[&str]) -> (i32, Value) {
        let output = self.run(&[arguments, &["--json"]].concat());
        let text = String::from_utf8(output.stdout).unwrap();
        let value = serde_json::from_str(&text).unwrap_or_else(|_| panic!("{arguments:?}: {text}"));
        (output.status.code().unwrap(), value)
    }
}

#[test]
fn a_file_is_loaded_and_its_place_is_printed() {
    let trial = start("get");
    let output = trial.run(&["get", &format!("{}/a.bin", trial.site)]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let file = PathBuf::from(text.trim_end());
    assert_eq!(file, trial.folder.join("files").join("a.bin"));
    assert!(std::fs::read(file).unwrap() == content());

    // A folder is meant from where the command is given, and one address can stand for many files.
    let address = format!("{}/b[1-2].bin", trial.site);
    let (code, found) = trial.ask(&["get", &address, "--folder", "here"]);
    assert_eq!((code, found.as_array().unwrap().len()), (0, 2));
    assert_eq!(found[1]["state"], "finished");
    assert_eq!((found[1]["size"].as_u64(), found[1]["percent"].as_f64()), (Some(SIZE as u64), Some(100.)));
    assert!(std::fs::read(trial.folder.join("here/b2.bin")).unwrap() == content());

    let (code, found) = trial.ask(&["list"]);
    assert_eq!((code, found.as_array().unwrap().len()), (0, 3));
    // A finished file stays when it leaves the list.
    assert_eq!(trial.ask(&["remove", "1"]), (0, serde_json::json!([])));
    assert_eq!(trial.ask(&["list"]).1.as_array().unwrap().len(), 2);
    assert!(trial.folder.join("files/a.bin").exists());
}

#[test]
fn what_fails_is_said() {
    let trial = start("fail");
    let (code, found) = trial.ask(&["get", &format!("{}/missing.bin", trial.site)]);
    assert_eq!((code, found[0]["state"].as_str()), (1, Some("failed")));
    assert!(found[0]["error"].as_str().unwrap().contains("404"), "{found}");
    let wrong = "0".repeat(64);
    let (code, found) = trial.ask(&["get", &format!("{}/x.bin", trial.site), "--sha256", &wrong]);
    assert_eq!((code, found[0]["state"].as_str()), (1, Some("failed")));
    assert!(!trial.folder.join("files/x.bin").exists());
    for (arguments, expected) in [
        (vec!["get"], 2),
        (vec!["get", "ftp://a.example/x"], 1),
        (vec!["show", "99"], 1),
        (vec!["pause", "99"], 1),
        (vec!["remove", "all"], 2),
    ] {
        let (code, found) = trial.ask(&arguments);
        assert_eq!(code, expected, "{arguments:?}");
        assert!(found["error"].is_string(), "{arguments:?}");
    }
    assert_eq!(trial.run(&["gett"]).status.code(), Some(2));
}

#[test]
fn a_download_goes_on_without_its_command() {
    let trial = start("goes-on");
    trial.is_slow.store(true, Ordering::Relaxed);
    let address = format!("{}/slow.bin", trial.site);
    let begin = Instant::now();
    let (code, found) = trial.ask(&["get", &address, "--connections", "2", "--background"]);
    // Whoever reads the output does not wait for the program in the background.
    assert!(begin.elapsed() < Duration::from_secs(5), "{:?}", begin.elapsed());
    assert_eq!((code, found[0]["id"].as_u64()), (0, Some(1)));
    let (code, found) = trial.ask(&["wait", "1", "--seconds", "2"]);
    assert_eq!((code, found[0]["state"].as_str()), (3, Some("downloading")));
    let received = found[0]["received"].as_u64().unwrap();
    assert!(received > 0 && received < SIZE as u64, "{found}");
    let (code, status) = trial.ask(&["status"]);
    assert!(code == 0 && status["isRunning"] == true && status["downloading"] == 1, "{status}");
    assert!(status["memory"].as_u64().unwrap() > 100_000 && status["processorPercent"].is_f64(), "{status}");
    assert_eq!(trial.ask(&["pause", "all"]).1[0]["state"], "paused");
    // Paused is over too, but not as it was meant.
    assert_eq!(trial.ask(&["wait", "1"]).0, 1);

    // After a while nobody is there any more, and a look at the list starts nobody.
    let begin = Instant::now();
    while inbox::lock(&trial.data()).unwrap().is_none() {
        assert!(begin.elapsed() < Duration::from_secs(15), "the program in the background stays");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(trial.ask(&["status"]).1["isRunning"], false);
    let found = trial.ask(&["list"]).1;
    assert!(found[0]["state"] == "paused" && found[0]["received"].as_u64().unwrap() >= received, "{found}");
    assert!(inbox::lock(&trial.data()).unwrap().is_some());

    trial.is_slow.store(false, Ordering::Relaxed);
    assert_eq!(trial.ask(&["resume", "1"]).0, 0);
    let (code, found) = trial.ask(&["wait"]);
    // It may be finished before the question, and then there is nothing left to wait for.
    assert_eq!(code, 0, "{found}");
    assert!(std::fs::read(trial.folder.join("files/slow.bin")).unwrap() == content());
    assert_eq!(std::fs::read_dir(trial.data().join("answers")).unwrap().count(), 0);
}

#[test]
fn an_address_can_be_looked_at() {
    let trial = start("look");
    let (code, found) = trial.ask(&["look", &format!("{}/a%20b.bin", trial.site)]);
    assert_eq!(
        (code, found["name"].as_str(), found["size"].as_u64()),
        (0, Some("a b.bin"), Some(SIZE as u64))
    );
    assert!(found["isResumable"] == true && found["video"].is_null());
    assert_eq!(trial.ask(&["look", &format!("{}/missing", trial.site)]).0, 1);
    assert_eq!(trial.ask(&["list"]).1, serde_json::json!([]));
}

#[test]
fn nobody_takes_letters_beside_a_window() {
    let trial = start("beside");
    let data = trial.data();
    inbox::send(&data, &Letter::add("https://a.example/x".into())).unwrap();
    let lock = inbox::lock(&data).unwrap();
    assert!(lock.is_some());
    remote::run_in_background(&data).unwrap();
    assert_eq!(inbox::take(&data), [Letter::add("https://a.example/x".into())]);
}
