//! YouTube needs two programs of others: yt-dlp, which follows how its videos are found, and Deno, which runs the
//! script of the page for it. Downspout brings both by itself, straight from their makers, and keeps them new. They
//! are not in its packages, because there they would be too old after some weeks.

use std::{
    env::consts::{ARCH, EXE_SUFFIX, OS},
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use anyhow::{Context as _, Result, ensure};
use reqwest::{Client, Response};
use sha2::{Digest as _, Sha256};
use tokio::sync::Mutex;

use crate::{engine::transfer, platform};

pub const NAMES: [&str; 2] = ["yt-dlp", "deno"];

/// How often it looks for new versions by itself.
const FRESH: Duration = Duration::from_secs(24 * 60 * 60);

/// The window and a video may want them at the same moment.
static BRINGING: Mutex<()> = Mutex::const_new(());

struct Helper {
    name: &'static str,
    /// What its makers call the file for this computer.
    file: String,
    from: &'static str,
    /// Holds the checksum.
    sums: String,
}

/// None for a computer that they have no program for.
fn helpers() -> Option<[Helper; 2]> {
    let yt_dlp = match (OS, ARCH) {
        ("windows", "aarch64") => "yt-dlp_arm64.exe",
        ("windows", _) => "yt-dlp.exe",
        ("macos", _) => "yt-dlp_macos",
        ("linux", "x86_64") => "yt-dlp_linux",
        ("linux", "aarch64") => "yt-dlp_linux_aarch64",
        _ => return None,
    };
    let system = match OS {
        "windows" => "pc-windows-msvc",
        "macos" => "apple-darwin",
        _ => "unknown-linux-gnu",
    };
    let deno = format!("deno-{ARCH}-{system}.zip");
    Some([
        Helper {
            name: "yt-dlp",
            file: yt_dlp.into(),
            from: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/",
            sums: "SHA2-256SUMS".into(),
        },
        Helper {
            name: "deno",
            sums: format!("{deno}.sha256sum"),
            file: deno,
            from: "https://github.com/denoland/deno/releases/latest/download/",
        },
    ])
}

fn folder() -> PathBuf {
    platform::data_folder().join("programs")
}

/// Where such programs are. Ours come first, because they are kept new.
pub fn folders() -> Vec<PathBuf> {
    let mut folders = vec![folder()];
    if let Some(path) = std::env::var_os("PATH") {
        folders.extend(std::env::split_paths(&path));
    }
    let home = platform::home();
    // A window that was not started from a terminal does not know these.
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
    let name = format!("{program}{EXE_SUFFIX}");
    folders().into_iter().map(|folder| folder.join(&name)).find(|file| file.is_file())
}

/// Looked for new versions not long ago.
pub fn is_fresh() -> bool {
    let looked = fs::metadata(folder().join("looked")).and_then(|about| about.modified());
    looked.is_ok_and(|time| SystemTime::now().duration_since(time).is_ok_and(|age| age < FRESH))
}

/// Brings what is missing or old. Says whether something is new.
pub async fn bring() -> Result<bool> {
    let _alone = BRINGING.lock().await;
    let helpers = helpers().context("There is no yt-dlp for this kind of computer")?;
    let folder = folder();
    platform::make_private_folder(&folder)?;
    let client = transfer::client(false)?;
    // Side by side, because each takes some seconds.
    let [first, second] = &helpers;
    let (first, second) =
        tokio::join!(bring_one(&client, &folder, first), bring_one(&client, &folder, second));
    let is_new = first? | second?;
    fs::write(folder.join("looked"), "")?;
    Ok(is_new)
}

async fn get(client: &Client, address: &str) -> Result<Response> {
    // Without the address in the message, which is long and says nothing to most people.
    let answer = client.get(address).send().await.map_err(reqwest::Error::without_url);
    let answer = answer.and_then(|answer| answer.error_for_status().map_err(reqwest::Error::without_url));
    answer.context("Could not load yt-dlp and Deno")
}

async fn bring_one(client: &Client, folder: &Path, helper: &Helper) -> Result<bool> {
    let sums = get(client, &format!("{}{}", helper.from, helper.sums)).await?.text().await?;
    let wanted = checksum(&sums, &helper.file).context("Could not load yt-dlp and Deno")?;
    let (note, program) =
        (folder.join(format!("{}.sha256", helper.name)), folder.join(format!("{}{EXE_SUFFIX}", helper.name)));
    if program.is_file() && fs::read_to_string(&note).is_ok_and(|has| has == wanted) {
        return Ok(false);
    }
    let mut answer = get(client, &format!("{}{}", helper.from, helper.file)).await?;
    let mut content = Vec::with_capacity(answer.content_length().unwrap_or(0).min(1 << 28) as usize);
    while let Some(chunk) = tokio::time::timeout(transfer::LONGEST_SILENCE, answer.chunk()).await?? {
        content.extend_from_slice(&chunk);
    }
    let is_zip = helper.file.ends_with(".zip");
    let new = folder.join(format!("{}.{}.new", helper.name, std::process::id()));
    let place = (new.clone(), program, note);
    let unpacked = tokio::task::spawn_blocking(move || {
        let (new, program, note) = place;
        let found: String = Sha256::digest(&content).iter().map(|byte| format!("{byte:02x}")).collect();
        ensure!(found == wanted, "The checksum of a program for YouTube is wrong, so it was thrown away");
        if is_zip {
            // The program is all that is in there.
            let mut archive = zip::ZipArchive::new(io::Cursor::new(content))?;
            io::copy(&mut archive.by_index(0)?, &mut fs::File::create(&new)?)?;
        } else {
            fs::write(&new, content)?;
        }
        #[cfg(unix)]
        fs::set_permissions(&new, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
        // Windows does not replace one that runs. The old one is good enough until the next look.
        fs::rename(&new, &program)?;
        fs::write(note, wanted)?;
        Ok(())
    });
    let result = unpacked.await?;
    if result.is_err() {
        _ = fs::remove_file(new);
    }
    result.map(|()| true)
}

/// Some lists have a line for each file, others only say one checksum.
fn checksum(sums: &str, file: &str) -> Option<String> {
    let line = sums.lines().find(|line| line.split_whitespace().next_back() == Some(file));
    let mut words = line.unwrap_or(sums).split_whitespace();
    let word = words.find(|word| word.len() == 64 && word.bytes().all(|byte| byte.is_ascii_hexdigit()))?;
    Some(word.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_are_found_in_both_kinds_of_lists() {
        let (one, two) = ("a1".repeat(32), "b2".repeat(32));
        let many = format!("{one}  yt-dlp\n{two}  yt-dlp_linux\n");
        assert_eq!(checksum(&many, "yt-dlp_linux"), Some(two));
        let windows = format!(
            "\r\nAlgorithm : SHA256\r\nHash      : {}\r\nPath      : C:\\deno.zip\r\n",
            one.to_uppercase()
        );
        assert_eq!(checksum(&windows, "deno.zip"), Some(one));
        assert_eq!(checksum("<html>Not found</html>", "deno.zip"), None);
    }

    #[tokio::test]
    #[ignore = "loads 85 MB from GitHub"]
    async fn both_come_and_run() {
        let is_new = bring().await.unwrap();
        println!("new: {is_new}");
        assert!(is_fresh() && !bring().await.unwrap());
        for name in NAMES {
            let said = std::process::Command::new(folder().join(name)).arg("--version").output().unwrap();
            assert!(said.status.success(), "{name}");
        }
    }
}
