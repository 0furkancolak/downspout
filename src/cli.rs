//! The commands. They are in English in every language, because scripts and other programs read them, with `--json` or
//! without.

use std::{
    fmt::Write as _,
    io::{IsTerminal as _, Write as _},
    ops::RangeInclusive,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, anyhow, ensure};
use serde_json::{Value, json};

use crate::{
    engine::{
        self, Wish,
        transfer::{self, MOST_CONNECTIONS},
        video::{self, Quality},
    },
    format,
    remote::{self, Answer, Item, Request},
    usage::Usage,
};

pub const HELP: &str = "\
downspout [ADDRESS...]            open the window, and download the addresses there
downspout get ADDRESS...          download, wait until it is finished, and print the file
downspout look ADDRESS            say what is behind an address: name, size, qualities of a video
downspout list                    show all downloads
downspout show ID...              show some of them
downspout status                  show the speed, and what Downspout takes from the processor and the memory
downspout wait [ID...]            wait until they are finished. Without a number, for all
downspout pause ID...|all         stop them. They go on later where they stopped
downspout resume ID...|all        go on
downspout restart ID...           load them again from the first byte
downspout remove ID...            take them off the list. Unfinished files are deleted, finished ones stay

Options of get:
  --folder FOLDER      where the file goes. Without it, where the settings say
  --name NAME          the name of the file, for one address
  --quality QUALITY    for a video in pieces (.m3u8, .mpd, or a page with one): best, audio, or a height such as 720
  --connections N      1 to 32. Without it, as many as make it faster
  --sha256 SUM         the file only gets its name when this is right, for one address
  --page ADDRESS       the page with the link, which some servers ask for
  --at HH:MM           begin when the clock shows this
  --background         do not wait. Print the numbers of the downloads

Option of remove:
  --trash              also move finished files to the trash

Options of get and wait:
  --seconds N          wait no longer than that. The downloads go on

Options of all commands:
  --json               print JSON: a list of downloads, or an object with \"error\"

Downloads belong to the window when it is open, and otherwise to a program in the background that ends by itself. So
they go on when a command is interrupted: `downspout pause ID` stops them. part[01-12].rar stands for twelve files.

Exit codes: 0 everything worked, 1 something failed or was paused, 2 the command was wrong, 3 not finished in time.
";

const COMMANDS: [&str; 10] =
    ["get", "look", "list", "show", "status", "wait", "pause", "resume", "restart", "remove"];

/// Between two questions while a command waits. Often at first, so that a small file is not late.
const POLL: RangeInclusive<Duration> = Duration::from_millis(20)..=Duration::from_millis(400);

/// One letter holds so many wishes at most, also with long addresses.
const WISHES_AT_ONCE: usize = 50;

#[derive(Debug, Default, PartialEq)]
struct Options {
    /// Addresses or numbers.
    words: Vec<String>,
    is_json: bool,
    folder: Option<PathBuf>,
    name: Option<String>,
    quality: Option<Quality>,
    connections: Option<usize>,
    sha256: Option<String>,
    page: Option<String>,
    at: Option<u16>,
    is_background: bool,
    seconds: Option<u64>,
    trashes: bool,
}

/// The code for the end of the program, or None when the arguments are for the window.
pub fn run(arguments: &[String], data_folder: &Path) -> Option<i32> {
    let (command, rest) = arguments.split_first()?;
    match command.as_str() {
        "--version" | "version" => print(&format!("downspout {}\n", env!("CARGO_PKG_VERSION"))),
        "--help" | "-h" | "help" => print(HELP),
        "background" => {
            // Nobody reads what it says.
            return Some(remote::run_in_background(data_folder).is_err().into());
        }
        command if COMMANDS.contains(&command) => return Some(carry_out(command, rest, data_folder)),
        word if !word.starts_with('-') && engine::parse_address(word).is_err() => {
            eprintln!("downspout: {word} is neither a command nor an address. See downspout --help");
            return Some(2);
        }
        _ => return None,
    }
    Some(0)
}

/// A reader that stopped listening, such as `head`, is no reason to panic.
fn print(text: &str) {
    _ = std::io::stdout().write_all(text.as_bytes());
}

fn print_json(value: &Value) {
    print(&format!("{value:#}\n"));
}

fn carry_out(command: &str, arguments: &[String], data_folder: &Path) -> i32 {
    // Also when the rest cannot be read, because whoever asks for JSON reads nothing else.
    let is_json = arguments.iter().any(|argument| argument == "--json");
    let result = match read_options(command, arguments) {
        Ok(options) => execute(command, options, data_folder).map_err(|error| (1, error)),
        Err(error) => Err((2, error)),
    };
    result.unwrap_or_else(|(code, error)| {
        match is_json {
            true => print_json(&json!({ "error": format!("{error:#}") })),
            false => eprintln!("downspout: {error:#}"),
        }
        code
    })
}

fn read_options(command: &str, arguments: &[String]) -> Result<Options> {
    let mut options = Options::default();
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        // Both `--name x` and `--name=x`.
        let (flag, joined) = match argument.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_owned())),
            _ => (argument.as_str(), None),
        };
        if !flag.starts_with("--") {
            options.words.push(argument.clone());
            continue;
        }
        let of = |commands: &[&str]| {
            ensure!(commands.contains(&command), "{command} has no option {flag}. See downspout --help");
            Ok(())
        };
        let mut value = || {
            joined
                .clone()
                .or_else(|| arguments.next().cloned())
                .with_context(|| format!("{flag} needs a value"))
        };
        match flag {
            "--json" => options.is_json = true,
            "--trash" => {
                of(&["remove"])?;
                options.trashes = true;
            }
            "--seconds" => {
                of(&["get", "wait"])?;
                options.seconds = Some(value()?.parse().context("--seconds needs a number")?);
            }
            _ => {
                of(&["get"])?;
                match flag {
                    // The program in the background has another folder to begin with.
                    "--folder" => options.folder = Some(std::path::absolute(value()?)?),
                    "--name" => options.name = Some(value()?),
                    "--quality" => options.quality = Some(read_quality(&value()?)?),
                    "--connections" => {
                        let count =
                            value()?.parse().ok().filter(|count| (1..=MOST_CONNECTIONS).contains(count));
                        options.connections =
                            Some(count.context("--connections needs a number from 1 to 32")?);
                    }
                    "--sha256" => options.sha256 = Some(value()?),
                    "--page" => options.page = Some(engine::parse_address(&value()?)?.into()),
                    "--at" => {
                        options.at = Some(read_minute(&value()?).context("--at needs a time such as 23:30")?)
                    }
                    "--background" => options.is_background = true,
                    _ => return Err(anyhow!("{command} has no option {flag}. See downspout --help")),
                }
            }
        }
    }
    let count = options.words.len();
    match command {
        "list" | "status" => ensure!(count == 0, "{command} takes no words. See downspout --help"),
        "look" => ensure!(count == 1, "look needs one address"),
        "get" => ensure!(count > 0, "get needs an address"),
        "wait" => {}
        _ => ensure!(count > 0, "{command} needs the number of a download. See downspout list"),
    }
    match command {
        "get" | "look" => {}
        "pause" | "resume" if options.words == ["all"] => {}
        _ => _ = numbers(&options.words)?,
    }
    Ok(options)
}

fn numbers(words: &[String]) -> Result<Vec<u64>> {
    let read =
        |word: &String| word.parse().with_context(|| format!("{word} is not the number of a download"));
    words.iter().map(read).collect()
}

fn read_quality(text: &str) -> Result<Quality> {
    match text {
        "best" => Ok(Quality::Best),
        "audio" => Ok(Quality::Audio),
        height => {
            let height = height.strip_suffix('p').unwrap_or(height).parse();
            Ok(Quality::Height(height.context("--quality needs best, audio, or a height such as 720")?))
        }
    }
}

fn read_minute(text: &str) -> Option<u16> {
    let (hour, minute) = text.split_once(':')?;
    let (hour, minute): (u16, u16) = (hour.parse().ok()?, minute.parse().ok()?);
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

fn execute(command: &str, options: Options, data_folder: &Path) -> Result<i32> {
    if command == "look" {
        return look(&options);
    }
    if command == "get" {
        return get(options, data_folder);
    }
    if command == "status" {
        return status(&options, data_folder);
    }
    let is_json = options.is_json;
    let ids = match options.words.as_slice() {
        [word] if word == "all" => {
            // What is finished is left alone by both.
            remote::list(data_folder)?.iter().map(|item| item.id).collect()
        }
        words => numbers(words)?,
    };
    let request = match command {
        "list" => {
            let items = remote::list(data_folder)?;
            if items.is_empty() && !is_json {
                print("No downloads\n");
            } else {
                show(&items, is_json);
            }
            return Ok(0);
        }
        "show" => {
            show(&pick(remote::list(data_folder)?, &ids)?, is_json);
            return Ok(0);
        }
        "wait" => {
            let items = remote::list(data_folder)?;
            let ids: Vec<u64> = match ids.is_empty() {
                true => items.iter().filter(|item| !item.is_over()).map(|item| item.id).collect(),
                false => pick(items, &ids)?.iter().map(|item| item.id).collect(),
            };
            return wait(&ids, &options, data_folder);
        }
        "pause" => Request::Pause { ids: ids.clone() },
        "resume" => Request::Resume { ids: ids.clone() },
        "restart" => Request::Restart { ids: ids.clone() },
        _ => Request::Remove { ids: ids.clone(), trashes: options.trashes },
    };
    let answer = remote::ask(data_folder, request)?;
    // What was removed is not there any more.
    let left: Vec<Item> = answer.downloads.into_iter().filter(|item| ids.contains(&item.id)).collect();
    if is_json || !left.is_empty() {
        show(&left, is_json);
    }
    Ok(0)
}

fn status(options: &Options, data_folder: &Path) -> Result<i32> {
    let mut answer = remote::status(data_folder)?;
    if answer.is_some() {
        // Work is counted between two looks.
        std::thread::sleep(Duration::from_millis(1100));
        answer = remote::status(data_folder)?;
    }
    let items = answer.as_ref().map(|answer| answer.downloads.as_slice()).unwrap_or_default();
    let count = |state: &str| items.iter().filter(|item| item.state == state).count();
    let speed: u64 = items.iter().map(|item| item.bytes_per_second).sum();
    let connections: usize = items.iter().map(|item| item.connections).sum();
    let usage = answer.as_ref().and_then(|answer| answer.usage);
    if options.is_json {
        print_json(&json!({
            "isRunning": answer.is_some(),
            "downloading": count("downloading"),
            "queued": count("queued"),
            "bytesPerSecond": speed,
            "connections": connections,
            "processorPercent": usage.map(|usage| usage.processor_percent),
            "memory": usage.map(|usage| usage.memory),
        }));
        return Ok(0);
    }
    if answer.is_none() {
        print("Downspout is not running, so it takes nothing\n");
        return Ok(0);
    }
    print(&format!("Downloading: {}, waiting: {}\n", count("downloading"), count("queued")));
    print(&format!("Speed: {}, connections: {connections}\n", format::speed(speed)));
    if let Some(usage) = usage {
        print(&format!("Processor: {:.1} % of all cores\n", usage.processor_percent));
        print(&format!("Memory: {}\n", format::bytes(usage.memory)));
    }
    Ok(0)
}

fn pick(items: Vec<Item>, ids: &[u64]) -> Result<Vec<Item>> {
    for id in ids {
        ensure!(items.iter().any(|item| item.id == *id), "There is no download {id}");
    }
    Ok(items.into_iter().filter(|item| ids.contains(&item.id)).collect())
}

fn get(options: Options, data_folder: &Path) -> Result<i32> {
    let mut wishes = Vec::new();
    for word in &options.words {
        let mut addresses = engine::addresses(word);
        if addresses.is_empty() {
            // For the reason why it is none.
            addresses.push(engine::parse_address(word).with_context(|| word.clone())?.into());
        }
        for url in addresses {
            let is_video = engine::parse_address(&url).is_ok_and(|url| video::is_video_page(&url));
            wishes.push(Wish {
                url,
                page: options.page.clone(),
                name: options.name.clone(),
                folder: options.folder.clone(),
                connections: options.connections,
                sha256: options.sha256.clone(),
                video: options.quality.or(is_video.then_some(Quality::Best)),
                begins: options.at.map(engine::next_time),
                ..Wish::default()
            });
        }
    }
    let is_single = wishes.len() == 1;
    ensure!(is_single || options.name.is_none(), "--name is for one address");
    ensure!(is_single || options.sha256.is_none(), "--sha256 is for one address");
    let (mut ids, mut last) = (Vec::new(), Answer::default());
    for wishes in wishes.chunks(WISHES_AT_ONCE) {
        last = remote::ask(data_folder, Request::Add { wishes: wishes.to_vec() })?;
        ids.append(&mut last.ids);
    }
    if options.is_background {
        let items: Vec<Item> = last.downloads.into_iter().filter(|item| ids.contains(&item.id)).collect();
        show(&items, options.is_json);
        return Ok(0);
    }
    wait(&ids, &options, data_folder)
}

/// Until all are over. A person sees how far it is meanwhile.
fn wait(ids: &[u64], options: &Options, data_folder: &Path) -> Result<i32> {
    let is_watched = std::io::stderr().is_terminal() && !options.is_json;
    let begin = Instant::now();
    let mut has_told_hours = false;
    let items = loop {
        let answer = remote::ask(data_folder, Request::List)?;
        let items: Vec<Item> = answer.downloads.into_iter().filter(|item| ids.contains(&item.id)).collect();
        if is_watched {
            eprint!("\r\x1b[2K{}", progress(&items, answer.usage));
        }
        // One that is gone was removed by somebody.
        let is_over = items.iter().all(Item::is_over);
        let is_late = options.seconds.is_some_and(|seconds| begin.elapsed().as_secs() >= seconds);
        if is_over || is_late {
            break items;
        }
        if answer.is_outside_hours && !has_told_hours {
            has_told_hours = true;
            eprintln!(
                "downspout: the settings allow downloads only in certain hours, so this waits for them"
            );
        }
        std::thread::sleep((begin.elapsed() / 20).clamp(*POLL.start(), *POLL.end()));
    };
    if is_watched {
        eprint!("\r\x1b[2K");
    }
    if options.is_json {
        show(&items, true);
    } else {
        for item in &items {
            match (item.state.as_str(), &item.file) {
                // Only the files, so that another program can take them.
                ("finished", Some(file)) => print(&format!("{}\n", file.display())),
                ("failed", _) => {
                    eprintln!("downspout: {}: {}", item.name, item.error.as_deref().unwrap_or("It failed"));
                }
                (state, _) => eprintln!("downspout: {} is {state}, number {}", item.name, item.id),
            }
        }
    }
    Ok(match () {
        () if items.len() < ids.len() => 1,
        () if items.iter().all(|item| item.state == "finished") => 0,
        () if items.iter().all(Item::is_over) => 1,
        () => 3,
    })
}

fn progress(items: &[Item], usage: Option<Usage>) -> String {
    let speed = items.iter().map(|item| item.bytes_per_second).sum();
    let received = items.iter().map(|item| item.received).sum();
    let done = items.iter().filter(|item| item.is_over()).count();
    let mut line = match items {
        [item] => item.percent.map(|percent| format!("{percent:.1} %  ")).unwrap_or_default(),
        items => format!("{done} of {}  ", items.len()),
    };
    _ = write!(line, "{}  {}", format::bytes(received), format::speed(speed));
    if let Some(seconds) = items.iter().filter_map(|item| item.seconds_left).max() {
        _ = write!(line, "  {} left", format::duration(seconds));
    }
    if let Some(usage) = usage {
        let memory = format::bytes(usage.memory);
        _ = write!(line, "  processor {:.0} %  memory {memory}", usage.processor_percent);
    }
    line
}

fn show(items: &[Item], is_json: bool) {
    if is_json {
        return print_json(&json!(items));
    }
    let mut text = String::new();
    for item in items {
        let percent = item.percent.map(|percent| format!("{percent:.0} %")).unwrap_or_default();
        let size = item.size.map(format::bytes).unwrap_or_default();
        _ = write!(text, "{:>4}  {:<11}  {percent:>5}  {size:>9}  {}", item.id, item.state, item.name);
        if item.bytes_per_second > 0 {
            _ = write!(text, "  {}", format::speed(item.bytes_per_second));
        }
        if let Some(begins) = item.begins {
            _ = write!(text, "  begins {}", format::moment(begins));
        }
        if let Some(error) = &item.error {
            _ = write!(text, "  {error}");
        }
        text.push('\n');
    }
    print(&text);
}

/// Asks the server, and loads nothing.
fn look(options: &Options) -> Result<i32> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let found = runtime.block_on(async {
        let source = engine::source(&options.words[0])?;
        let is_list = video::is_video_page(&source.url);
        let opened = source.open(&transfer::client(false)?, true).await;
        let (head, response) = opened.map_err(|failure| anyhow!(failure.text()))?;
        let kind = response.headers().get("content-type").and_then(|kind| kind.to_str().ok());
        let kind = kind.map(|kind| kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase());
        drop(response);
        let is_page = kind.as_deref() == Some("text/html");
        let offer = match is_list || is_page {
            true => Some(video::offer(&source.url, None, source.secrets.clone()).await),
            false => None,
        };
        // A page without a video is still a page. A list that cannot be read is worth nothing.
        let offer = offer.transpose().or_else(|error| if is_page { Ok(None) } else { Err(error) })?;
        anyhow::Ok(json!({
            "url": source.url.as_str(),
            "name": head.name,
            "size": head.size,
            "type": kind,
            "isResumable": head.is_resumable,
            "video": offer,
        }))
    })?;
    if options.is_json {
        print_json(&found);
        return Ok(0);
    }
    let text = |value: &Value| value.as_str().unwrap_or("unknown").to_owned();
    let size = |value: &Value| value.as_u64().map_or("unknown".into(), format::bytes);
    print(&format!("Name: {}\nType: {}\n", text(&found["name"]), text(&found["type"])));
    let video = &found["video"];
    if video.is_null() {
        let resumable = if found["isResumable"] == true { "yes" } else { "no" };
        print(&format!("Size: {}\nCan go on after a break: {resumable}\n", size(&found["size"])));
        return Ok(0);
    }
    print(&format!("Video: {}\n", text(&video["title"])));
    if let Some(seconds) = video["seconds"].as_u64() {
        print(&format!("Length: {}\n", format::duration(seconds)));
    }
    for height in video["heights"].as_array().into_iter().flatten() {
        print(&format!("--quality {}: about {}\n", height["height"], size(&height["size"])));
    }
    print("--quality best, --quality audio\n");
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(command: &str, arguments: &str) -> Result<Options> {
        let arguments: Vec<String> = arguments.split_whitespace().map(str::to_owned).collect();
        read_options(command, &arguments)
    }

    #[test]
    fn options_are_understood() {
        let options =
            read("get", "a.example/x --quality 720p --at 23:30 --connections=4 --json --name y").unwrap();
        assert_eq!(options.words, ["a.example/x"]);
        assert_eq!((options.quality, options.at), (Some(Quality::Height(720)), Some(23 * 60 + 30)));
        assert_eq!((options.connections, options.name.as_deref()), (Some(4), Some("y")));
        assert!(options.is_json && read("get", "x.y --folder z").unwrap().folder.unwrap().is_absolute());
        assert!(
            read("pause", "all").is_ok() && read("wait", "").is_ok() && read("remove", "3 4 --trash").is_ok()
        );
    }

    #[test]
    fn wrong_commands_are_refused() {
        // `remove all` is left out on purpose: it is too easy to say.
        for (command, wrong) in [
            ("get", ""),
            ("get", "a.example --name"),
            ("get", "a.example --at 25:00"),
            ("get", "a.example --connections 33"),
            ("get", "a.example --trash"),
            ("get", "a.example --unknown"),
            ("list", "3"),
            ("status", "3"),
            ("pause", ""),
            ("pause", "x"),
            ("remove", "all"),
            ("remove", "3 --name x"),
        ] {
            assert!(read(command, wrong).is_err(), "{command} {wrong}");
        }
    }

    #[test]
    fn the_help_has_every_command() {
        for command in COMMANDS {
            assert!(HELP.contains(&format!("\ndownspout {command} ")), "{command}");
        }
        assert!(HELP.lines().all(|line| line.len() <= 120));
    }
}
