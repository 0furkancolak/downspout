//! The way from a browser to the window. The browser starts this program, writes a message to its input and reads the
//! answer: it only does so for the extension that the file made by `connect` names.

use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};

use crate::{
    engine::{parse_address, transfer::Secrets, video},
    files,
    inbox::{self, Letter},
    language::{self, say},
    platform, settings,
};

const HOST: &str = "app.downspout.host";

/// It follows from the key in `extension/manifest.json`, so it is the same on every computer.
const CHROMIUM_ORIGIN: &str = "chrome-extension://kgfhkjcibmfocjijdhddogfanljglkff/";
const FIREFOX_ID: &str = "extension@downspout.local";

/// Browsers allow more, but one address never needs it.
const LONGEST_MESSAGE: u32 = 256 * 1024;

const EXTENSION: [(&str, &[u8]); 13] = [
    ("manifest.json", include_bytes!("../extension/manifest.json")),
    ("_locales/en/messages.json", include_bytes!("../extension/_locales/en/messages.json")),
    ("_locales/tr/messages.json", include_bytes!("../extension/_locales/tr/messages.json")),
    ("_locales/de/messages.json", include_bytes!("../extension/_locales/de/messages.json")),
    ("_locales/es/messages.json", include_bytes!("../extension/_locales/es/messages.json")),
    ("background.js", include_bytes!("../extension/background.js")),
    ("button.js", include_bytes!("../extension/button.js")),
    ("popup.html", include_bytes!("../extension/popup.html")),
    ("popup.js", include_bytes!("../extension/popup.js")),
    ("icon-16.png", include_bytes!("../extension/icon-16.png")),
    ("icon-32.png", include_bytes!("../extension/icon-32.png")),
    ("icon-48.png", include_bytes!("../extension/icon-48.png")),
    ("icon-128.png", include_bytes!("../extension/icon-128.png")),
];

struct Browser {
    name: &'static str,
    /// What the Mac calls its app.
    app: &'static str,
    /// Its folder in the home of the user. It is there when the browser was used.
    mac: &'static str,
    linux: &'static str,
    /// Below `HKEY_CURRENT_USER\Software`.
    windows: &'static str,
    is_firefox: bool,
}

const BROWSERS: [Browser; 6] = [
    Browser {
        name: "Chrome",
        app: "Google Chrome",
        mac: "Library/Application Support/Google/Chrome",
        linux: ".config/google-chrome",
        windows: r"Google\Chrome",
        is_firefox: false,
    },
    Browser {
        name: "Edge",
        app: "Microsoft Edge",
        mac: "Library/Application Support/Microsoft Edge",
        linux: ".config/microsoft-edge",
        windows: r"Microsoft\Edge",
        is_firefox: false,
    },
    Browser {
        name: "Brave",
        app: "Brave Browser",
        mac: "Library/Application Support/BraveSoftware/Brave-Browser",
        linux: ".config/BraveSoftware/Brave-Browser",
        windows: r"BraveSoftware\Brave-Browser",
        is_firefox: false,
    },
    Browser {
        name: "Vivaldi",
        app: "Vivaldi",
        mac: "Library/Application Support/Vivaldi",
        linux: ".config/vivaldi",
        windows: r"Vivaldi",
        is_firefox: false,
    },
    Browser {
        name: "Chromium",
        app: "Chromium",
        mac: "Library/Application Support/Chromium",
        linux: ".config/chromium",
        windows: r"Chromium",
        is_firefox: false,
    },
    Browser {
        name: "Firefox",
        app: "Firefox",
        mac: "Library/Application Support/Mozilla",
        linux: ".mozilla",
        windows: r"Mozilla",
        is_firefox: true,
    },
];

/// The page of a browser where an extension is added.
pub const EXTENSIONS_PAGE: &str = "chrome://extensions";

/// Written when the extension says something, so that the window sees that it is there.
const GREETING: &str = "greeting";

/// The browsers whose page for extensions this program can open. Those of Windows and Linux refuse such an address from
/// another program, and Firefox has no such page.
pub fn with_page() -> Vec<&'static str> {
    let folders = [PathBuf::from("/Applications"), platform::home().join("Applications")];
    let is_here = |browser: &&Browser| {
        folders.iter().any(|folder| folder.join(format!("{}.app", browser.app)).is_dir())
    };
    let can_open = BROWSERS.iter().filter(|browser| cfg!(target_os = "macos") && !browser.is_firefox);
    can_open.filter(is_here).map(|browser| browser.name).collect()
}

/// Opens the page for extensions in one of `with_page`.
pub fn open_page(name: &str) -> Result<()> {
    let browser = BROWSERS.iter().find(|browser| browser.name == name).context("The browser is not known")?;
    let status = Command::new("/usr/bin/open").args(["-a", browser.app, EXTENSIONS_PAGE]).status();
    ensure!(status.is_ok_and(|status| status.success()), "Could not open {name}");
    Ok(())
}

/// Forgets that an extension was here, to notice the next one.
pub fn forget_greeting(data_folder: &Path) {
    _ = fs::remove_file(data_folder.join(GREETING));
}

pub fn was_greeted(data_folder: &Path) -> bool {
    data_folder.join(GREETING).exists()
}

/// Whether a browser started the program: it names its extension, or the file that led it here.
pub fn is_called_by_browser(first_argument: &str) -> bool {
    first_argument.starts_with("chrome-extension://") || first_argument.ends_with(&format!("{HOST}.json"))
}

/// Writes the extension to a folder, for the browser to load.
pub fn unpack_extension(data_folder: &Path) -> Result<PathBuf> {
    let folder = data_folder.join("extension");
    for (name, content) in EXTENSION {
        let file = folder.join(name);
        let parent = file.parent().unwrap_or(&folder);
        fs::create_dir_all(parent).with_context(|| format!("Could not make {}", parent.display()))?;
        fs::write(&file, content).with_context(|| format!("Could not write {name}"))?;
    }
    Ok(folder)
}

/// Tells every browser of this user where the program is. Gives the names of the browsers.
pub fn connect(data_folder: &Path) -> Result<Vec<&'static str>> {
    let program = std::env::current_exe().context("Could not find out where Downspout is")?;
    // macOS runs an app that was not moved out of its download from a passing place.
    ensure!(
        !program.components().any(|part| part.as_os_str() == "AppTranslocation"),
        "Move Downspout to the Applications folder first"
    );
    connect_program(&program, data_folder, &platform::home())
}

fn connect_program(program: &Path, data_folder: &Path, home: &Path) -> Result<Vec<&'static str>> {
    let mut connected = Vec::new();
    for browser in &BROWSERS {
        let manifest = manifest(browser, program);
        if cfg!(windows) {
            let kind = if browser.is_firefox { "firefox" } else { "chromium" };
            let file = data_folder.join(format!("{kind}-{HOST}.json"));
            files::write(&file, &manifest)?;
            if is_known_to_windows(browser) {
                let key = format!(r"HKCU\Software\{}\NativeMessagingHosts\{HOST}", browser.windows);
                let status =
                    quiet("reg").args(["add", &key, "/ve", "/t", "REG_SZ", "/f", "/d"]).arg(&file).status();
                ensure!(status.is_ok_and(|status| status.success()), "Could not connect {}", browser.name);
                connected.push(browser.name);
            }
            continue;
        }
        let folder = home.join(if cfg!(target_os = "macos") { browser.mac } else { browser.linux });
        if !folder.is_dir() {
            continue;
        }
        let hosts = match browser.is_firefox && !cfg!(target_os = "macos") {
            true => "native-messaging-hosts",
            false => "NativeMessagingHosts",
        };
        let hosts = folder.join(hosts);
        fs::create_dir_all(&hosts).with_context(|| format!("Could not connect {}", browser.name))?;
        let file = hosts.join(format!("{HOST}.json"));
        fs::write(&file, manifest).with_context(|| format!("Could not connect {}", browser.name))?;
        connected.push(browser.name);
    }
    Ok(connected)
}

fn is_known_to_windows(browser: &Browser) -> bool {
    let key = format!(r"HKCU\Software\{}", browser.windows);
    let status = quiet("reg").args(["query", &key]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    status.is_ok_and(|status| status.success())
}

/// A program without a window of its own.
fn quiet(program: &str) -> Command {
    #[cfg_attr(not(windows), expect(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command
}

fn manifest(browser: &Browser, program: &Path) -> String {
    let mut manifest = json!({
        "name": HOST,
        "description": "Hands downloads to Downspout",
        "path": program,
        "type": "stdio",
    });
    match browser.is_firefox {
        true => manifest["allowed_extensions"] = json!([FIREFOX_ID]),
        false => manifest["allowed_origins"] = json!([CHROMIUM_ORIGIN]),
    }
    manifest.to_string()
}

/// Talks to the browser until it closes the pipe.
pub fn serve(data_folder: &Path) -> Result<()> {
    language::choose(settings::load(data_folder).language.as_deref());
    let (mut input, mut output) = (std::io::stdin().lock(), std::io::stdout().lock());
    while let Some(message) = read_message(&mut input)? {
        let answer = answer(&message, data_folder)
            .unwrap_or_else(|error| json!({ "ok": false, "error": say(&format!("{error:#}")) }));
        write_message(&mut output, &answer)?;
    }
    Ok(())
}

fn answer(message: &[u8], data_folder: &Path) -> Result<Value> {
    let message: Value = serde_json::from_slice(message).context("The message could not be read")?;
    // Only the window looks for it, and that has made the folder already.
    _ = fs::write(data_folder.join(GREETING), "");
    if message["kind"] == "hello" {
        return Ok(json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }));
    }
    if message["kind"] == "offer" {
        let url = parse_address(message["url"].as_str().unwrap_or_default())?;
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let text = |name: &str| message[name].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
        let secrets = Secrets { cookie: text("cookie"), user_agent: text("userAgent"), ..Secrets::default() };
        let offer = runtime.block_on(video::offer(&url, text("page"), secrets))?;
        return Ok(json!({ "ok": true, "offer": offer }));
    }
    let letter: Letter = serde_json::from_value(message).context("The message is not known")?;
    ensure!(!matches!(letter, Letter::Ask { .. }), "The message is not known");
    if let Letter::Add { url, .. } = &letter {
        // Said now, because the browser lets go of the download after a yes.
        parse_address(url)?;
    }
    inbox::send(data_folder, &letter)?;
    open_window_if_closed(data_folder)?;
    Ok(json!({ "ok": true }))
}

/// Starts the app when it is not running. It finds the letter by itself.
pub fn open_window_if_closed(data_folder: &Path) -> Result<()> {
    if inbox::lock(data_folder)?.is_none() {
        return Ok(());
    }
    let program = platform::program()?;
    // Started through the system, the app belongs to the Dock and not to the browser.
    let app = program.ancestors().find(|folder| folder.extension().is_some_and(|ending| ending == "app"));
    let command = match app.filter(|_| cfg!(target_os = "macos")) {
        Some(app) => {
            let mut command = Command::new("/usr/bin/open");
            command.arg(app);
            command
        }
        None => Command::new(&program),
    };
    start_alone(command)
}

/// Starts a program that goes on when this one ends.
pub fn start_alone(mut command: Command) -> Result<()> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Its own group, so that it does not end with the browser or the terminal.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    {
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        keep_own_output();
        std::os::windows::process::CommandExt::creation_flags(
            &mut command,
            DETACHED_PROCESS | CREATE_BREAKAWAY_FROM_JOB,
        );
    }
    let started = command.spawn();
    // Some terminals hold on to all that they start and refuse the wish to leave. Without it the program still starts.
    #[cfg(windows)]
    let started = started.or_else(|_| {
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        std::os::windows::process::CommandExt::creation_flags(&mut command, DETACHED_PROCESS).spawn()
    });
    started.context("Could not open Downspout")?;
    Ok(())
}

/// A new program gets everything on Windows that is meant to be passed on, also what this one writes into. A script that
/// reads the output of a command would then wait until the program in the background ends too.
#[cfg(windows)]
fn keep_own_output() {
    use windows_sys::Win32::{
        Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation},
        System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
    };
    for name in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: a handle that is not there only makes the call fail.
        unsafe { SetHandleInformation(GetStdHandle(name), HANDLE_FLAG_INHERIT, 0) };
    }
}

/// None at the end of the input. A message begins with its length, in the byte order of the computer.
fn read_message(input: &mut impl Read) -> Result<Option<Vec<u8>>> {
    let mut length = [0; 4];
    match input.read_exact(&mut length) {
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        result => result?,
    }
    let length = u32::from_ne_bytes(length);
    ensure!(length <= LONGEST_MESSAGE, "The message is too long");
    let mut message = vec![0; length as usize];
    input.read_exact(&mut message)?;
    Ok(Some(message))
}

fn write_message(output: &mut impl Write, message: &Value) -> Result<()> {
    let message = message.to_string();
    output.write_all(&u32::try_from(message.len())?.to_ne_bytes())?;
    output.write_all(message.as_bytes())?;
    Ok(output.flush()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_go_there_and_back() {
        let mut pipe = Vec::new();
        write_message(&mut pipe, &json!({ "kind": "hello" })).unwrap();
        let mut input = pipe.as_slice();
        assert_eq!(read_message(&mut input).unwrap().unwrap(), br#"{"kind":"hello"}"#);
        assert!(read_message(&mut input).unwrap().is_none());
        assert!(read_message(&mut u32::MAX.to_ne_bytes().as_slice()).is_err());
    }

    #[test]
    fn only_web_addresses_come_in() {
        let folder = std::env::temp_dir().join(format!("downspout-browser-{}", std::process::id()));
        for wrong in [
            r#"{"kind":"add","url":"file:///etc/passwd"}"#,
            r#"{"kind":"delete"}"#,
            r#"{"kind":"ask","token":"1","request":{"do":"list"}}"#,
            "[]",
            "x",
        ] {
            assert!(answer(wrong.as_bytes(), &folder).is_err(), "{wrong}");
        }
        assert_eq!(answer(br#"{"kind":"hello"}"#, &folder).unwrap()["ok"], true);
        assert!(!folder.exists());
        fs::create_dir_all(&folder).unwrap();
        answer(br#"{"kind":"hello"}"#, &folder).unwrap();
        assert!(was_greeted(&folder));
        forget_greeting(&folder);
        assert!(!was_greeted(&folder));
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn only_browsers_that_are_there_are_connected() {
        let home = std::env::temp_dir().join(format!("downspout-home-{}", std::process::id()));
        let folder_of = |browser: &Browser| {
            home.join(if cfg!(target_os = "macos") { browser.mac } else { browser.linux })
        };
        let [chrome, .., firefox] = &BROWSERS;
        for browser in [chrome, firefox] {
            fs::create_dir_all(folder_of(browser)).unwrap();
        }
        let connected = connect_program(Path::new("/apps/downspout"), &home, &home).unwrap();
        assert_eq!(connected, ["Chrome", "Firefox"]);
        let file = folder_of(chrome).join("NativeMessagingHosts/app.downspout.host.json");
        let manifest: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        assert_eq!(manifest["path"], "/apps/downspout");
        assert_eq!(manifest["allowed_origins"][0], CHROMIUM_ORIGIN);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_browser_is_told_from_a_person() {
        assert!(is_called_by_browser(CHROMIUM_ORIGIN));
        assert!(is_called_by_browser("/home/me/.mozilla/native-messaging-hosts/app.downspout.host.json"));
        assert!(!is_called_by_browser("https://a.example/x.zip"));
    }
}
