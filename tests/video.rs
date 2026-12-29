//! Videos in pieces. ffmpeg makes them and afterwards judges the joined file: every frame has to be the one that was
//! sent. `cargo test --test video -- --ignored` needs it, and python3 for the server. Downspout needs neither.

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use downspout::engine::{
    Engine, Rules, Shown, State, Wish,
    transfer::Secrets,
    video::{self, Quality},
};
use tokio::runtime::Handle;
use url::Url;

struct Trial {
    folder: PathBuf,
    server: Child,
    site: String,
    engine: Engine,
}

impl Drop for Trial {
    fn drop(&mut self) {
        _ = self.server.kill();
        _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn run(program: &str, arguments: &str, folder: &Path) -> String {
    // A space inside of one is written as "|", and that one as "^".
    let arguments = arguments.split_whitespace().map(|argument| argument.replace('|', " ").replace('^', "|"));
    let output = Command::new(program).args(arguments).current_dir(folder).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

/// Twelve seconds of picture and sound, with frames that are shown in another order than they are decoded.
const FILM: &str = "-v error -f lavfi -i testsrc2=s=640x360:r=25 -f lavfi -i sine=440:r=48000 -t 12 \
    -c:v libx264 -preset veryfast -bf 2 -g 50 -c:a aac";

/// Two sizes and the sound on its own.
const APART: &str = "-v error -f lavfi -i testsrc2=s=1280x720:r=25 -f lavfi -i sine=440:r=44100 -t 12 \
    -map 0:v -map 0:v -map 1:a -c:v libx264 -preset veryfast -g 50 -s:v:0 1280x720 -s:v:1 640x360 -b:v:0 2M -b:v:1 500k -c:a aac";

fn start(test: &str, port: u16, rate: u64, film: &str) -> Trial {
    let folder = std::env::temp_dir().join(format!("downspout-video-{test}-{}", std::process::id()));
    let site = folder.join("site");
    std::fs::create_dir_all(&site).unwrap();
    std::fs::write(site.join("secret.key"), b"0123456789abcdef").unwrap();
    std::fs::write(site.join("key.txt"), "secret.key\nsecret.key\n").unwrap();
    run("ffmpeg", film, &site);
    let server = Command::new("python3")
        .args(["-m", "http.server", &port.to_string(), "--bind", "127.0.0.1"])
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
        connections: None,
        rate,
        hours: None,
    };
    let engine = Engine::start(folder.join("data"), rules, Handle::current()).unwrap();
    Trial { folder, server, site: format!("http://127.0.0.1:{port}/"), engine }
}

impl Trial {
    fn wish(&self, file: &str, quality: Quality) -> Wish {
        let url = format!("{}{file}", self.site);
        Wish { url, video: Some(quality), name: Some("My film".into()), ..Wish::default() }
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
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn load(&self, file: &str, quality: Quality) -> PathBuf {
        let id = self.engine.add(self.wish(file, quality)).unwrap();
        let shown = self.wait(id, file, |shown| shown.download.state == State::Finished).await;
        shown.download.file().unwrap()
    }

    /// The same frames as ffmpeg finds in the file on the server, at the same distances.
    fn judge(&self, file: &Path, original: &str, maps: &[&str]) {
        let site = self.folder.join("site");
        for (stream, map) in maps.iter().enumerate() {
            // ffmpeg does not read all of its own DASH lists to the end, so it gets the pieces themselves.
            let mut pieces: Vec<String> = std::fs::read_dir(&site)
                .unwrap()
                .map(|file| file.unwrap().file_name().into_string().unwrap())
                .filter(|name| name.contains(&format!("stream{stream}")))
                .collect();
            pieces.sort_by_key(|name| (!name.starts_with("init"), name.clone()));
            let (original, map_there) = match original.ends_with(".mpd") {
                true => (format!("concat:{}", pieces.join("^")), &map[..1]),
                false => (original.to_owned(), *map),
            };
            let frames = |file: &str, map: &str| {
                let more = if file.ends_with(".m3u8") { "-allowed_extensions ALL " } else { "" };
                let text =
                    run("ffmpeg", &format!("-v error {more}-i {file} -map 0:{map} -f framemd5 -"), &site);
                let lines = text.lines().filter(|line| !line.starts_with('#'));
                let sums: Vec<String> =
                    lines.map(|line| line.rsplit(',').next().unwrap().trim().to_owned()).collect();
                sums
            };
            let (ours, theirs) =
                (frames(&file.display().to_string().replace(' ', "|"), map), frames(&original, map_there));
            assert!(ours.len() > 200, "{} frames", ours.len());
            // The sound may begin or end with a frame of silence more, which players cut off.
            if *map == "v:0" || *map == "v:1" {
                assert_eq!(ours.len(), theirs.len(), "{map}");
            }
            let same = ours.iter().filter(|sum| theirs.contains(sum)).count();
            assert!(same + 3 >= ours.len(), "{map}: {same} of {} are the same", ours.len());
        }
        // Read through once more, where every complaint counts.
        let path = file.display().to_string();
        let output = Command::new("ffmpeg").args(["-v", "warning", "-i", &path, "-f", "null", "-"]).output();
        let output = output.unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stderr), "", "{original}");
    }
}

/// Kind, first moment and length of each stream.
fn streams(file: &Path) -> Vec<(String, f64, f64)> {
    let arguments = "-v error -show_entries stream=codec_type,start_time,duration -of csv=p=0";
    let mut arguments: Vec<&str> = arguments.split(' ').collect();
    arguments.push(file.to_str().unwrap());
    let output = Command::new("ffprobe").args(arguments).output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let read = |line: &str| {
        let mut words = line.trim().split(',');
        let mut next = || words.next().unwrap_or_default().to_owned();
        (next(), next().parse().unwrap_or(-1.), next().parse().unwrap_or(-1.))
    };
    text.lines().map(read).collect()
}

fn check_times(file: &Path, seconds: f64) {
    let streams = streams(file);
    assert_eq!(streams.len(), 2, "{streams:?}");
    let begin = streams.iter().map(|stream| stream.1).fold(f64::MAX, f64::min);
    assert!(begin.abs() < 0.01, "{streams:?}");
    for (_, start, length) in &streams {
        // Picture and sound begin together: 40 ms is one frame, and nobody hears or sees less than that.
        assert!(start.abs() < 0.04 && (length - seconds).abs() < 0.13, "{streams:?}");
    }
}

fn left_over(trial: &Trial, folder: &str) -> usize {
    std::fs::read_dir(trial.folder.join("files").join(folder)).unwrap().count()
}

macro_rules! joins {
    ($name:ident, $port:expr, $film:expr, $list:expr, $original:expr) => {
        #[tokio::test(flavor = "multi_thread")]
        #[ignore = "needs ffmpeg and python3"]
        async fn $name() {
            let trial = start(stringify!($name), $port, 0, &$film);
            let file = trial.load($list, Quality::Best).await;
            trial.judge(&file, $original, &["v:0", "a:0"]);
            check_times(&file, 12.);
            assert_eq!(left_over(&trial, "Video"), 1);
        }
    };
}

joins!(
    packets,
    18461,
    format!("{FILM} -hls_time 2 -hls_playlist_type vod film.m3u8"),
    "film.m3u8",
    "film.m3u8"
);
joins!(
    encrypted_packets,
    18462,
    format!("{FILM} -hls_time 2 -hls_playlist_type vod -hls_key_info_file key.txt film.m3u8"),
    "film.m3u8",
    "film.m3u8"
);
joins!(
    fragments,
    18463,
    format!("{FILM} -hls_time 2 -hls_playlist_type vod -hls_segment_type fmp4 film.m3u8"),
    "film.m3u8",
    "film.m3u8"
);
joins!(
    fragments_in_one_file,
    18464,
    format!(
        "{FILM} -hls_time 2 -hls_playlist_type vod -hls_segment_type fmp4 -hls_flags single_file film.m3u8"
    ),
    "film.m3u8",
    "film.m3u8"
);
joins!(
    dash_with_templates,
    18465,
    format!("{FILM} -seg_duration 2 -f dash film.mpd"),
    "film.mpd",
    "film.mpd"
);
joins!(
    dash_with_times,
    18466,
    format!("{FILM} -seg_duration 2 -use_template 1 -use_timeline 1 -f dash film.mpd"),
    "film.mpd",
    "film.mpd"
);
joins!(
    dash_with_a_list,
    18467,
    format!("{FILM} -seg_duration 2 -use_template 0 -use_timeline 0 -f dash film.mpd"),
    "film.mpd",
    "film.mpd"
);
joins!(
    dash_in_whole_files,
    18468,
    format!("{FILM} -seg_duration 2 -single_file 1 -f dash film.mpd"),
    "film.mpd",
    "film.mpd"
);

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs ffmpeg and python3"]
async fn a_video_comes_in_the_chosen_quality() {
    let film = format!(
        "{APART} -f hls -hls_time 2 -hls_playlist_type vod -master_pl_name film.m3u8 \
         -var_stream_map v:0,agroup:a|v:1,agroup:a|a:0,agroup:a part%v.m3u8"
    );
    let trial = start("quality", 18471, 0, &film);
    // A page that only names the list in its script.
    let page = "<title>My page</title><script>play({\"url\":\"\\/film.m3u8\"})</script>";
    std::fs::write(trial.folder.join("site/page.html"), page).unwrap();
    let url = Url::parse(&format!("{}page.html", trial.site)).unwrap();
    let offer = video::offer(&url, None, Secrets::default()).await.unwrap();
    assert_eq!(offer.heights.iter().map(|height| height.height).collect::<Vec<_>>(), [720, 360]);
    assert!(offer.has_audio && offer.title == "My page" && offer.seconds == Some(12), "{offer:?}");
    assert!(offer.heights[0].size.unwrap() > offer.heights[1].size.unwrap());

    let small = trial.load("page.html", Quality::Height(480)).await;
    assert!(small.starts_with(trial.folder.join("files/Video")), "{small:?}");
    trial.judge(&small, "part1.m3u8", &["v:0"]);
    trial.judge(&small, "part2.m3u8", &["a:0"]);
    check_times(&small, 12.);
    // The same address in another quality is another download.
    let sound = trial.load("page.html", Quality::Audio).await;
    assert!(sound.starts_with(trial.folder.join("files/Music")), "{sound:?}");
    let found = streams(&sound);
    assert!(found.len() == 1 && found[0].0 == "audio" && (found[0].2 - 12.).abs() < 0.1, "{found:?}");
    assert_eq!((left_over(&trial, "Video"), left_over(&trial, "Music")), (1, 1));
}

/// As with an advertisement: the clock starts anew in the middle.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs ffmpeg and python3"]
async fn a_clock_that_starts_anew_leaves_no_gap() {
    let trial = start("anew", 18472, 0, &format!("{FILM} -hls_time 2 -hls_playlist_type vod film.m3u8"));
    let list = trial.folder.join("site/film.m3u8");
    let text = std::fs::read_to_string(&list).unwrap();
    let (head, pieces) = text.split_at(text.find("#EXTINF").unwrap());
    let pieces = pieces.replace("#EXT-X-ENDLIST", "");
    std::fs::write(&list, format!("{head}{pieces}#EXT-X-DISCONTINUITY\n{pieces}#EXT-X-ENDLIST\n")).unwrap();
    let file = trial.load("film.m3u8", Quality::Best).await;
    check_times(&file, 24.);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs ffmpeg and python3"]
async fn a_video_can_be_paused_and_removed() {
    let film = format!("{FILM} -b:v 3M -minrate 3M -hls_time 1 -g 25 -hls_playlist_type vod film.m3u8");
    let trial = start("pause", 18473, 600_000, &film);
    let wish = Wish { connections: Some(2), ..trial.wish("film.m3u8", Quality::Best) };
    let id = trial.engine.add(wish).unwrap();
    trial.wait(id, "the first bytes", |shown| shown.received > 1_000_000).await;
    trial.engine.pause(&[id]);
    trial.wait(id, "the pause", |shown| shown.connections == 0).await;
    let partial = trial.folder.join("files/Video/My film.part");
    let size = || -> u64 {
        std::fs::read_dir(&partial).unwrap().map(|file| file.unwrap().metadata().unwrap().len()).sum()
    };
    let before = size();
    assert!(before > 100_000);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(size(), before, "it went on after the pause");
    trial.engine.resume(&[id]);
    let shown = trial.wait(id, "the rest", |shown| shown.connections > 0).await;
    assert!(shown.received >= before - 100, "what was here is used again: {} of {before}", shown.received);
    trial.engine.remove(&[id], false).unwrap();
    let begin = Instant::now();
    while partial.exists() {
        assert!(begin.elapsed() < Duration::from_secs(10));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// `DOWNSPOUT_STREAM` is the address of a list somewhere else.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the network"]
async fn a_real_stream() {
    let Ok(address) = std::env::var("DOWNSPOUT_STREAM") else { return };
    let trial = start("real", 18474, 0, "-version");
    let url = Url::parse(&address).unwrap();
    println!("{:?}", video::offer(&url, None, Secrets::default()).await.map_err(|error| error.to_string()));
    for (name, quality) in [("best", Quality::Best), ("sound", Quality::Audio)] {
        let begin = Instant::now();
        let wish = Wish { url: address.clone(), ..trial.wish("", quality) };
        let id = trial.engine.add(wish).unwrap();
        let shown = loop {
            let shown = trial.engine.shown().into_iter().find(|shown| shown.download.id == id).unwrap();
            if matches!(shown.download.state, State::Finished | State::Failed) {
                break shown;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        let Some(file) = shown.download.file().filter(|_| shown.download.error.is_none()) else {
            println!("{name}: {:?}", shown.download.error);
            continue;
        };
        println!("{name}: {:?} bytes in {:.1?}, {:?}", shown.download.size, begin.elapsed(), streams(&file));
        let path = file.display().to_string();
        let output = Command::new("ffmpeg").args(["-v", "warning", "-i", &path, "-f", "null", "-"]).output();
        println!("complaints: {:?}", String::from_utf8_lossy(&output.unwrap().stderr));
    }
}

/// With a yt-dlp that says what the real one says about YouTube, only that the files are here.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs ffmpeg and python3"]
async fn youtube_only_says_where_the_files_are() {
    use std::os::unix::fs::PermissionsExt as _;
    let trial =
        start("youtube", 18475, 0, &format!("{FILM} -seg_duration 2 -single_file 1 -f dash film.mpd"));
    let file = |id: u32, ext: &str, picture: &str, sound: &str, name: &str, height: &str| {
        format!(
            r#"{{"format_id": "{id}", "ext": "{ext}", "vcodec": "{picture}", "acodec": "{sound}", "height": {height},
            "tbr": 500.5, "protocol": "https", "url": "{}{name}", "http_headers": {{"User-Agent": "Test"}}}}"#,
            trial.site
        )
    };
    let formats = [
        file(140, "m4a", "none", "mp4a.40.2", "film-stream1.mp4", "null"),
        file(134, "mp4", "avc1.4d401e", "none", "film-stream0.mp4", "360"),
    ];
    let about = format!(r#"{{"title": "From there", "duration": 12, "formats": [{}]}}"#, formats.join(","));
    let programs = trial.folder.join("programs");
    std::fs::create_dir_all(&programs).unwrap();
    std::fs::write(trial.folder.join("about.json"), about).unwrap();
    let script = format!("#!/bin/sh\ncat '{}'\n", trial.folder.join("about.json").display());
    std::fs::write(programs.join("yt-dlp"), script).unwrap();
    std::fs::set_permissions(programs.join("yt-dlp"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_downspout"));
        let path = format!("{}:{}", programs.display(), std::env::var("PATH").unwrap());
        command.env("PATH", path).env("DOWNSPOUT_DATA_DIR", trial.folder.join("other")).args(arguments);
        let output = command.arg("--folder").arg(trial.folder.join("here")).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        PathBuf::from(String::from_utf8(output.stdout).unwrap().trim_end())
    };
    let video = run(&["get", "https://www.youtube.com/watch?v=abc"]);
    assert_eq!(video.file_name().unwrap(), "From there.mp4");
    trial.judge(&video, "film.mpd", &["v:0", "a:0"]);
    check_times(&video, 12.);
    let sound = run(&["get", "https://youtu.be/abc", "--quality", "audio"]);
    assert!(sound.extension().unwrap() == "m4a" && streams(&sound).len() == 1);
}
