//! YouTube has no list that others could read, and it changes how its player gets the pieces again and again. yt-dlp
//! follows that. It is a program of its own that the person installs, and it only says where the files are: loading
//! and joining them is done here, as for every other page.

use std::{path::PathBuf, process::Stdio, time::Duration};

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::Value;
use tokio::process::Command;
use url::Url;

use super::manifest::{self, LIVE, Manifest, PROTECTED, Picture, Place};
use crate::platform;

pub const MISSING: &str = "YouTube needs the free program yt-dlp. Install it in Settings, Videos.";

/// It runs a script of the page first, which takes a while.
const LONGEST_LOOK: Duration = Duration::from_secs(90);

/// What somebody without the button types into a terminal. The same brings a new version.
pub const BY_HAND: &str = if cfg!(windows) {
    "winget install --id yt-dlp.yt-dlp --exact"
} else if cfg!(target_os = "macos") {
    "brew install yt-dlp deno"
} else {
    "pipx install \"yt-dlp[default]\""
};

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

pub fn find(program: &str) -> Option<PathBuf> {
    let name = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    folders().into_iter().map(|folder| folder.join(&name)).find(|file| file.is_file())
}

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

/// Lets the system install yt-dlp or a newer one, and with it Deno, which runs the script of the page.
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

/// The last thing it complained about, without its own marks.
fn complaint(said: &[u8]) -> String {
    let said = String::from_utf8_lossy(said);
    let line = said.lines().rev().find_map(|line| line.strip_prefix("ERROR: "));
    let line = line.or_else(|| said.lines().next_back()).unwrap_or("no reason given");
    // What follows asks the person to report it to its makers.
    let line = line.split("; please report").next().unwrap_or(line);
    line.chars().take(300).collect()
}

/// What there is, and the title. It gets the address and nothing about the person.
pub async fn look(url: &Url) -> Result<(Manifest, Option<String>)> {
    let mut command = Command::new(find("yt-dlp").context(MISSING)?);
    // It looks for something that runs JavaScript in there.
    command.env("PATH", std::env::join_paths(folders())?);
    command.args(["--ignore-config", "--no-warnings", "--encoding", "utf-8", "--no-cache-dir"]);
    command.args(["--dump-single-json", "--no-playlist", "--playlist-items", "1", "--", url.as_str()]);
    command.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let output = tokio::time::timeout(LONGEST_LOOK, command.output()).await;
    let output = output.context("YouTube did not say in time which video it has")?;
    let output = output.context("Could not start yt-dlp")?;
    if !output.status.success() {
        bail!("YouTube gave no video. A newer yt-dlp often helps. It says: {}", complaint(&output.stderr));
    }
    let mut about: Value =
        serde_json::from_slice(&output.stdout).context("The answer of yt-dlp could not be read")?;
    // A list of videos gives the first.
    if let Some(first) = about["entries"].as_array_mut().and_then(|entries| entries.first_mut()) {
        about = first.take();
    }
    read(&about)
}

fn read(about: &Value) -> Result<(Manifest, Option<String>)> {
    ensure!(about["is_live"] != true, LIVE);
    let formats = about["formats"].as_array().map(Vec::as_slice).unwrap_or_default();
    let codec = |format: &Value, kind: &str| {
        format[kind].as_str().filter(|codec| *codec != "none").map(str::to_owned)
    };
    let place = |format: &Value| {
        let is_file = matches!(format["protocol"].as_str(), Some("https" | "http"));
        let url = Url::parse(format["url"].as_str().filter(|_| is_file)?).ok()?;
        Some(Place::File(url))
    };
    let rate = |format: &Value| (format["tbr"].as_f64().unwrap_or(0.) * 1000.) as u64;
    // The same sound with the loud and the quiet evened out is not the original.
    let is_original = |format: &&Value| !format["format_id"].as_str().unwrap_or_default().contains("drc");
    let is_open = |format: &&Value| format["has_drm"] != true;
    // They come with the best last.
    let sound = formats.iter().rev().filter(is_open).filter(is_original).find_map(|format| {
        let is_sound = format["ext"] == "m4a" && codec(format, "vcodec").is_none();
        Some((place(format).filter(|_| is_sound)?, rate(format), format))
    });
    let pictures = formats.iter().filter(is_open).filter(|format| format["ext"] == "mp4");
    let pictures = pictures.filter_map(|format| {
        let codecs = codec(format, "vcodec")?;
        let has_sound = codec(format, "acodec").is_some();
        // One file with both is small and old. It is only taken when there is nothing else.
        if has_sound && sound.is_some() {
            return None;
        }
        let (own, more) = match &sound {
            Some((place, rate, _)) => (Some(place.clone()), *rate),
            None => (None, 0),
        };
        let height = format["height"].as_u64().map(|height| height as u32);
        let picture = Picture { height, rate: rate(format) + more, place: place(format)?, sound: own };
        Some((manifest::rank(&codecs), picture))
    });
    let pictures = manifest::choose(pictures.collect());
    if pictures.is_empty() && sound.is_none() {
        ensure!(formats.iter().any(|format| is_open(&format)), PROTECTED);
        bail!("YouTube gave no file for this video. A newer yt-dlp often helps.");
    }
    // The addresses only work for whoever seems to be the one that asked for them.
    let of = sound.as_ref().map(|(_, _, format)| *format).or(formats.last());
    let user_agent = of.and_then(|format| format["http_headers"]["User-Agent"].as_str());
    let found = Manifest {
        pictures,
        sound: sound.map(|(place, ..)| place),
        seconds: about["duration"].as_f64().map(|seconds| seconds as u64),
        user_agent: user_agent.map(str::to_owned),
    };
    Ok((found, about["title"].as_str().map(str::to_owned)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_best_files_are_chosen() {
        let file = |id: &str, ext: &str, picture: &str, sound: &str, height: Option<u32>, rate: f64| {
            json!({ "format_id": id, "ext": ext, "vcodec": picture, "acodec": sound, "height": height, "tbr": rate,
                "protocol": "https", "url": format!("https://a.example/{id}"), "http_headers": { "User-Agent": "x" } })
        };
        let mut protected = file("138", "mp4", "avc1", "none", Some(4320), 90000.);
        protected["has_drm"] = json!(true);
        let about = json!({ "title": "A film", "duration": 63.5, "formats": [
            file("140", "m4a", "none", "mp4a.40.2", None, 128.),
            file("140-drc", "m4a", "none", "mp4a.40.2", None, 128.),
            file("251", "webm", "none", "opus", None, 160.),
            file("18", "mp4", "avc1.42", "mp4a.40.2", Some(360), 900.),
            file("134", "mp4", "avc1.4d", "none", Some(360), 500.),
            file("137", "mp4", "avc1.64", "none", Some(1080), 4000.),
            file("399", "mp4", "av01.0", "none", Some(1080), 5000.),
            file("401", "mp4", "av01.0", "none", Some(2160), 12000.),
            protected,
        ] });
        let (found, title) = read(&about).unwrap();
        assert_eq!(
            (title.as_deref(), found.seconds, found.user_agent.as_deref()),
            (Some("A film"), Some(63), Some("x"))
        );
        let at = |id: &str| Place::File(Url::parse(&format!("https://a.example/{id}")).unwrap());
        assert_eq!(found.sound, Some(at("140")));
        let heights: Vec<_> =
            found.pictures.iter().map(|one| (one.height.unwrap(), one.place.clone())).collect();
        assert_eq!(heights, [(2160, at("401")), (1080, at("137")), (360, at("134"))]);
        assert!(found.pictures[1].rate == 4_128_000 && found.pictures[1].sound == Some(at("140")));
        assert!(read(&json!({ "is_live": true })).is_err() && read(&json!({ "formats": [] })).is_err());
    }
}
