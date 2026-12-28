//! Videos in pieces, with the real yt-dlp and ffmpeg and a server on this computer.
//! `cargo test --test video -- --ignored` needs both, and python3 for the server.

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use downspout::engine::{
    Engine, Rules, Shown, State, Wish,
    video::{self, Quality},
};
use tokio::runtime::Handle;

struct Trial {
    folder: PathBuf,
    server: Child,
    url: String,
    engine: Engine,
}

impl Drop for Trial {
    fn drop(&mut self) {
        _ = self.server.kill();
        _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn run(program: &str, arguments: &str, folder: &Path) -> String {
    // A space inside of one is written as "|".
    let arguments = arguments.split(' ').map(|argument| argument.replace('|', " "));
    let output = Command::new(program).args(arguments).current_dir(folder).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

/// Twenty seconds in two sizes, with the sound on its own.
fn start(test: &str, port: u16, rate: u64) -> Trial {
    let folder = std::env::temp_dir().join(format!("downspout-video-{test}-{}", std::process::id()));
    let site = folder.join("site");
    std::fs::create_dir_all(&site).unwrap();
    run(
        "ffmpeg",
        "-v error -f lavfi -i testsrc2=s=1280x720:r=25 -f lavfi -i sine=440 -t 20 -map 0:v -map 0:v -map 1:a \
         -c:v libx264 -preset ultrafast -g 50 -s:v:0 1280x720 -s:v:1 640x360 -c:a aac -f hls -hls_time 2 \
         -hls_playlist_type vod -master_pl_name film.m3u8 -var_stream_map v:0,agroup:a|v:1,agroup:a|a:0,agroup:a \
         part%v.m3u8",
        &site,
    );
    let port_text = port.to_string();
    let server = Command::new("python3")
        .args(["-m", "http.server", &port_text, "--bind", "127.0.0.1"])
        .current_dir(&site)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        std::thread::sleep(Duration::from_millis(50));
    }
    let rules = Rules {
        folder: folder.join("files"),
        sorts_into_folders: true,
        running: 3,
        connections: Some(1),
        rate,
        hours: None,
    };
    let engine = Engine::start(folder.join("data"), rules, Handle::current()).unwrap();
    Trial { folder, server, url: format!("http://127.0.0.1:{port}/film.m3u8"), engine }
}

impl Trial {
    fn wish(&self, quality: Quality) -> Wish {
        Wish { url: self.url.clone(), video: Some(quality), name: Some("My film".into()), ..Wish::default() }
    }

    async fn wait(&self, id: u64, what: &str, is_so: impl Fn(&Shown) -> bool) -> Shown {
        let begin = Instant::now();
        loop {
            let shown = self.engine.shown().into_iter().find(|shown| shown.download.id == id).unwrap();
            if is_so(&shown) {
                return shown;
            }
            assert!(begin.elapsed() < Duration::from_secs(60), "{what}: {shown:?}");
            assert_ne!(shown.download.state, State::Failed, "{:?}", shown.download.error);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

fn streams(file: &Path) -> String {
    let arguments = "-v error -show_entries stream=codec_type,height:format=duration -of csv=p=0";
    let mut arguments: Vec<&str> = arguments.split(' ').collect();
    arguments.push(file.to_str().unwrap());
    String::from_utf8(Command::new("ffprobe").args(arguments).output().unwrap().stdout).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs yt-dlp, ffmpeg and python3"]
async fn a_video_comes_in_the_chosen_quality() {
    let trial = start("quality", 18461, 0);
    let offer = video::offer(&trial.url, None).await.unwrap();
    assert_eq!(offer.heights.iter().map(|height| height.height).collect::<Vec<_>>(), [720, 360]);
    assert!(offer.joins && offer.has_audio, "{offer:?}");

    let small = trial.engine.add(trial.wish(Quality::Height(480))).unwrap();
    // The same address in another quality is another download.
    let sound = trial.engine.add(trial.wish(Quality::Audio)).unwrap();
    assert_ne!(small, sound);
    let small = trial.wait(small, "the film", |shown| shown.download.state == State::Finished).await;
    let sound = trial.wait(sound, "the sound", |shown| shown.download.state == State::Finished).await;
    let small = small.download.file().unwrap();
    assert!(small.starts_with(trial.folder.join("files/Video")), "{small:?}");
    let about = streams(&small);
    assert!(about.contains("video,360") && about.contains("audio") && about.contains("20."), "{about}");
    let sound = sound.download.file().unwrap();
    assert!(sound.starts_with(trial.folder.join("files/Music")), "{sound:?}");
    assert!(!streams(&sound).contains("video"));
    // Nothing else is left.
    for folder in ["Video", "Music"] {
        assert_eq!(std::fs::read_dir(trial.folder.join("files").join(folder)).unwrap().count(), 1);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs yt-dlp, ffmpeg and python3"]
async fn a_video_can_be_paused_and_removed() {
    let trial = start("pause", 18462, 400_000);
    let id = trial.engine.add(trial.wish(Quality::Best)).unwrap();
    trial.wait(id, "the first bytes", |shown| shown.received > 300_000).await;
    trial.engine.pause(&[id]);
    trial.wait(id, "the pause", |shown| shown.connections == 0).await;
    let partial = trial.folder.join("files/Video/My film.part");
    let size = || -> u64 {
        std::fs::read_dir(&partial).unwrap().map(|file| file.unwrap().metadata().unwrap().len()).sum()
    };
    let before = size();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(size(), before, "it went on after the pause");
    trial.engine.resume(&[id]);
    trial.wait(id, "the rest", |shown| shown.received > 600_000).await;
    trial.engine.remove(&[id], false).unwrap();
    let begin = Instant::now();
    while partial.exists() {
        assert!(begin.elapsed() < Duration::from_secs(10));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
