//! Videos that a page plays in pieces. There is no single file behind them, so `yt-dlp` finds out what there is and
//! puts it together, with `ffmpeg` for picture and sound that come apart. Both are programs of their own that the
//! person installs. Copy protection stays as it is: such videos fail.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader},
    process::{Child, Command},
};
use tokio_util::sync::CancellationToken;
use url::Url;

use super::{
    name,
    transfer::{Failure, Live},
};
use crate::platform;

pub const MISSING: &str = "Videos from pages need yt-dlp. Install it in Settings, Videos.";

/// Some pages make it work for a while before they say what they have.
const LONGEST_LOOK: Duration = Duration::from_secs(90);

/// Pieces of a stream at the same time, when the settings leave it open.
const PIECES: usize = 8;

/// Marks our lines among everything else that it says.
const MARK: &str = "downspout:";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Quality {
    Best,
    /// No more lines than that.
    Height(u32),
    Audio,
}

impl Quality {
    /// What is asked for first, and what is taken when a page does not have it.
    fn wanted(self, joins: bool) -> String {
        match (self, joins) {
            (Self::Best, true) => "bv*+ba/b".into(),
            (Self::Best, false) => "b/bv*".into(),
            (Self::Height(most), true) => format!("bv*[height<={most}]+ba/b[height<={most}]/b"),
            (Self::Height(most), false) => format!("b[height<={most}]/b/bv*"),
            (Self::Audio, _) => "ba[ext=m4a]/ba/b".into(),
        }
    }
}

/// What a page has to offer, for the person to choose from.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub title: String,
    pub seconds: Option<u64>,
    pub heights: Vec<Height>,
    pub has_audio: bool,
    /// Without ffmpeg the best qualities cannot be put together, so they are left out.
    pub joins: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Height {
    pub height: u32,
    /// With the sound. An estimate for most pages.
    pub size: Option<u64>,
}

/// Pages that play videos and do not give them as a file.
pub fn is_video_page(url: &Url) -> bool {
    const HOSTS: [&str; 14] = [
        "youtube.com",
        "youtu.be",
        "vimeo.com",
        "dailymotion.com",
        "twitch.tv",
        "tiktok.com",
        "instagram.com",
        "facebook.com",
        "x.com",
        "twitter.com",
        "reddit.com",
        "soundcloud.com",
        "bilibili.com",
        "streamable.com",
    ];
    let host = url.host_str().unwrap_or_default();
    let is_known = HOSTS
        .iter()
        .any(|known| host.strip_suffix(known).is_some_and(|front| front.is_empty() || front.ends_with('.')));
    let path = url.path().to_ascii_lowercase();
    is_known && path.len() > 1 || path.ends_with(".m3u8") || path.ends_with(".mpd")
}

/// Where such programs are when the window was not started from a terminal, which knows more places.
fn folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> =
        std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
    let home = platform::home();
    if cfg!(windows) {
        folders.extend([home.join(r"AppData\Local\Microsoft\WinGet\Links"), home.join(r"scoop\shims")]);
    } else {
        folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        folders.extend([home.join(".local/bin"), home.join(".deno/bin")]);
    }
    // A folder such as "." would be wherever the browser was started.
    folders.retain(|folder| folder.is_absolute());
    folders
}

/// What somebody without the button types into a terminal.
pub const BY_HAND: &str = if cfg!(windows) {
    "winget install --id yt-dlp.yt-dlp --exact"
} else if cfg!(target_os = "macos") {
    "brew install yt-dlp ffmpeg deno"
} else {
    "pipx install \"yt-dlp[default]\""
};

/// The program of the system that installs others. Linux has too many, and most ask for a password.
pub fn installer() -> Option<PathBuf> {
    match std::env::consts::OS {
        "windows" => find("winget").or_else(|| {
            let file = platform::home().join(r"AppData\Local\Microsoft\WindowsApps\winget.exe");
            // It is an alias, which does not count as a file.
            std::fs::symlink_metadata(&file).is_ok().then_some(file)
        }),
        "macos" => find("brew"),
        _ => None,
    }
}

/// Lets the system install yt-dlp, and with it ffmpeg and Deno, which it needs for some pages.
pub fn install() -> Result<()> {
    let program = installer().context("This computer has nothing that could install it")?;
    let mut command = std::process::Command::new(program);
    command.args(BY_HAND.split(' ').skip(1)).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command
            .args(["--accept-source-agreements", "--accept-package-agreements"])
            .creation_flags(0x0800_0000);
    }
    let output = command.output().context("Could not start the installation")?;
    // winget also fails when everything is there and new.
    if find("yt-dlp").is_none() {
        let said = if output.stderr.is_empty() { &output.stdout } else { &output.stderr };
        bail!("The installation did not work: {}", complaint(said));
    }
    Ok(())
}

pub fn find(program: &str) -> Option<PathBuf> {
    let name = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    folders().into_iter().map(|folder| folder.join(&name)).find(|file| file.is_file())
}

fn joins() -> bool {
    find("ffmpeg").is_some() && find("ffprobe").is_some()
}

fn helper(page: Option<&str>) -> Result<Command> {
    let program = find("yt-dlp").context(MISSING)?;
    let mut command = Command::new(program);
    // It looks for ffmpeg and for something that runs JavaScript in there.
    command.env("PATH", std::env::join_paths(folders())?);
    command.args(["--ignore-config", "--no-warnings", "--encoding", "utf-8", "--no-cache-dir"]);
    if let Some(page) = page.and_then(|page| Url::parse(page).ok()) {
        command.arg("--add-headers").arg(format!("Referer:{page}"));
    }
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    // It starts others, and they have to end with it.
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    Ok(command)
}

async fn stop(child: &mut Child) {
    if let Some(id) = child.id() {
        #[cfg(unix)]
        if let Some(group) = rustix::process::Pid::from_raw(id as i32) {
            _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
        #[cfg(windows)]
        {
            let mut kill = Command::new("taskkill");
            kill.args(["/T", "/F", "/PID", &id.to_string()]).creation_flags(0x0800_0000);
            _ = kill.stdout(Stdio::null()).stderr(Stdio::null()).status().await;
        }
    }
    _ = child.kill().await;
}

/// The last thing it complained about, without its own marks.
fn complaint(said: &[u8]) -> String {
    let said = String::from_utf8_lossy(said);
    let line = said.lines().rev().find_map(|line| line.strip_prefix("ERROR: "));
    let line = line.or_else(|| said.lines().next_back()).unwrap_or("no reason given");
    // What follows asks the person to report it to its makers.
    let line = line.split("; please report").next().unwrap_or(line);
    line.chars().take(300).collect()
}

/// Everything the page says about the video.
async fn look(url: &str, page: Option<&str>, wanted: &str) -> Result<Value> {
    let mut command = helper(page)?;
    command.args([
        "--dump-single-json",
        "--no-playlist",
        "--playlist-items",
        "1",
        "--format",
        wanted,
        "--",
        url,
    ]);
    let mut child = command.spawn().context("Could not start yt-dlp")?;
    let (mut output, mut errors) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let (mut said, mut complained) = (Vec::new(), Vec::new());
    let reading = async { tokio::join!(output.read_to_end(&mut said), errors.read_to_end(&mut complained)) };
    if tokio::time::timeout(LONGEST_LOOK, reading).await.is_err() {
        stop(&mut child).await;
        bail!("The page did not say in time which video it has");
    }
    if !child.wait().await?.success() {
        bail!("No video could be loaded from this page: {}", complaint(&complained));
    }
    let mut about: Value = serde_json::from_slice(&said).context("The answer of yt-dlp could not be read")?;
    // A page with several, or a list of them, gives the first.
    if let Some(first) = about["entries"].as_array_mut().and_then(|entries| entries.first_mut()) {
        about = first.take();
    }
    Ok(about)
}

fn size_of(format: &Value) -> Option<u64> {
    let size = ["filesize", "filesize_approx"].iter().find_map(|key| format[*key].as_f64());
    size.map(|size| size as u64).filter(|size| *size > 0)
}

pub async fn offer(url: &str, page: Option<&str>) -> Result<Offer> {
    let joins = joins();
    Ok(read_offer(&look(url, page, "b/bv*+ba/bv*/ba").await?, joins))
}

fn read_offer(about: &Value, joins: bool) -> Offer {
    let empty = Vec::new();
    let formats = about["formats"].as_array().unwrap_or(&empty);
    let has = |format: &Value, codec: &str| format[codec].as_str().is_some_and(|codec| codec != "none");
    let has_sound = |format: &&Value| has(format, "acodec");
    let only_sound = formats.iter().filter(|format| has(format, "acodec") && !has(format, "vcodec"));
    let sound = only_sound.clone().filter_map(size_of).max().unwrap_or(0);
    let mut heights: Vec<Height> = Vec::new();
    for format in formats.iter().filter(|format| joins || has_sound(format)) {
        let Some(height) = format["height"].as_u64().filter(|_| format["vcodec"] != "none") else { continue };
        let size = size_of(format).map(|size| if has_sound(&format) { size } else { size + sound });
        let height = height as u32;
        match heights.iter_mut().find(|known| known.height == height) {
            Some(known) => known.size = known.size.max(size),
            None => heights.push(Height { height, size }),
        }
    }
    heights.sort_by_key(|height| std::cmp::Reverse(height.height));
    Offer {
        title: about["title"].as_str().unwrap_or("video").to_owned(),
        seconds: about["duration"].as_f64().map(|seconds| seconds as u64),
        heights,
        has_audio: only_sound.count() > 0,
        joins,
    }
}

/// A video that is about to be loaded.
pub struct Found {
    pub title: String,
    pub size: Option<u64>,
    about: Value,
}

pub struct Job<'a> {
    pub url: &'a str,
    pub page: Option<&'a str>,
    pub quality: Quality,
    pub connections: Option<usize>,
    /// Bytes in a second. Zero is no limit.
    pub rate: u64,
    pub cancel: &'a CancellationToken,
}

impl Job<'_> {
    pub async fn find(&self) -> Result<Found, Failure> {
        let wanted = self.quality.wanted(joins());
        let about = tokio::select! {
            () = self.cancel.cancelled() => return Err(Failure::Stopped),
            about = look(self.url, self.page, &wanted) => about,
        };
        let about = about.map_err(|error| Failure::Final(format!("{error:#}")))?;
        let title = about["title"].as_str().unwrap_or("video").to_owned();
        let parts = about["requested_formats"].as_array();
        let size = match parts {
            Some(parts) => parts.iter().map(size_of).sum(),
            None => size_of(&about),
        };
        Ok(Found { title, size, about })
    }

    /// Loads it into the folder, which belongs to this download alone. What an earlier try left there is used again.
    pub async fn load(&self, found: &Found, folder: &Path, live: &Live) -> Result<PathBuf, Failure> {
        let fail = |error: anyhow::Error| Failure::Final(format!("{error:#}"));
        let about = folder.join("about.json");
        std::fs::write(&about, found.about.to_string())
            .map_err(|error| Failure::Final(format!("Could not write the file: {error}")))?;
        let mut command = helper(self.page).map_err(fail)?;
        command.args(["--no-playlist", "--newline", "--progress", "--no-simulate", "--no-mtime"]);
        command.args(["--format", &self.quality.wanted(joins())]);
        // One that every player knows, when it does not cost quality.
        command.args(["--format-sort", "res,fps,ext"]);
        command.args(["--concurrent-fragments", &self.connections.unwrap_or(PIECES).to_string()]);
        command.args([
            "--progress-template",
            &format!(
                "download:{MARK}%(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.filename)s"
            ),
        ]);
        command.args(["--print", &format!("after_move:{MARK}file %(filepath)j")]);
        if self.rate > 0 {
            command.args(["--limit-rate", &self.rate.to_string()]);
        }
        command.arg("--paths").arg(folder).args(["--output", "video.%(ext)s"]);
        command.arg("--load-info-json").arg(&about);
        let mut child = command.spawn().context("Could not start yt-dlp").map_err(fail)?;
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut errors = child.stderr.take().unwrap();
        let mut complained = Vec::new();
        let mut file = None;
        let reading = async {
            // Picture and sound come one after the other. The counts begin again with each.
            let (mut before, mut current, mut of) = (0, 0, String::new());
            while let Ok(Some(line)) = lines.next_line().await {
                let Some(line) = line.trim().strip_prefix(MARK) else { continue };
                if let Some(path) = line.strip_prefix("file ") {
                    file = serde_json::from_str::<PathBuf>(path).ok();
                    continue;
                }
                let mut words = line.splitn(3, ' ');
                let Some(bytes) = words.next().and_then(|word| word.parse::<f64>().ok()) else { continue };
                let name = words.nth(1).unwrap_or_default();
                if of != name {
                    before += current;
                    name.clone_into(&mut of);
                }
                current = bytes as u64;
                live.show_progress(before + current, found.size);
            }
        };
        let both = async { tokio::join!(reading, errors.read_to_end(&mut complained)) };
        let is_stopped = tokio::select! {
            () = self.cancel.cancelled() => true,
            _ = both => false,
        };
        if is_stopped {
            stop(&mut child).await;
            return Err(Failure::Stopped);
        }
        let status = child.wait().await.map_err(|error| Failure::Final(error.to_string()))?;
        match file.filter(|file| status.success() && file.starts_with(folder)) {
            Some(file) => Ok(file),
            None => Err(Failure::Final(format!("The video could not be loaded: {}", complaint(&complained)))),
        }
    }
}

/// The title with the ending of the file that came.
pub fn name_for(title: &str, file: &Path) -> String {
    let ending = file.extension().and_then(|ending| ending.to_str()).unwrap_or("mp4");
    name::sanitize(&format!("{title}.{ending}"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_page_with_a_video_is_known_by_its_address() {
        let is_video = |url: &str| is_video_page(&Url::parse(url).unwrap());
        assert!(is_video("https://www.youtube.com/watch?v=x") && is_video("https://a.example/live.M3U8?x"));
        for other in ["https://www.youtube.com/", "https://notyoutube.com/watch", "https://a.example/x.mp4"] {
            assert!(!is_video(other), "{other}");
        }
    }

    #[test]
    fn heights_are_offered_once_and_with_their_sound() {
        let about = json!({ "title": "A film", "duration": 61.4, "formats": [
            { "vcodec": "none", "acodec": "opus", "filesize": 10 },
            { "vcodec": "vp9", "acodec": "none", "height": 1080, "filesize": 100 },
            { "vcodec": "avc1", "acodec": "none", "height": 1080, "filesize_approx": 80.5 },
            { "vcodec": "avc1", "acodec": "mp4a", "height": 360, "filesize": 30 },
            { "vcodec": "none", "acodec": "none", "height": 90 },
        ]});
        let offer = read_offer(&about, true);
        let heights: Vec<_> = offer.heights.iter().map(|height| (height.height, height.size)).collect();
        assert_eq!(heights, [(1080, Some(110)), (360, Some(30))]);
        assert_eq!((offer.seconds, offer.has_audio), (Some(61), true));
        // Without ffmpeg only what comes in one piece.
        assert_eq!(read_offer(&about, false).heights.len(), 1);
    }

    #[test]
    fn a_complaint_is_short() {
        let said = b"WARNING: old\nERROR: [x] 1: Video unavailable; please report this issue on ...";
        assert_eq!(complaint(said), "[x] 1: Video unavailable");
    }
}
