<div align="center">

<img src="brand/logo/app-icon.svg" width="112" alt="Logo of Downspout">

<h1>Downspout</h1>

A free download manager for macOS, Windows and Linux. It loads a file over several connections, and goes on where it stopped.

English | [Türkçe](README.tr.md)

</div>

![The window of Downspout: a list of downloads, and the parts and the speed of the selected one](docs/downspout.png)

## Get it

[Download the newest version](https://github.com/0furkancolak/downspout/releases/latest): the `.dmg` for a Mac, the `-setup.exe` for Windows, the `.deb` for Debian and Ubuntu, and the `.tar.gz` for other Linux distributions.

The packages are not signed yet. A Mac stops the app the first time: open it once, then choose **Open Anyway** in **System Settings, Privacy & Security**. Windows may ask too: choose **More info**, then **Run anyway**.

## What it does

- **Loads a file in parts.** Downspout begins with 8 connections and adds more, up to 32, for as long as that makes the download faster. One that is done takes over half of the longest part that is left.
- **Goes on after a pause, a broken line or a restart.** If the file on the server changed in between, it starts again and never mixes the two.
- **Takes the place of the browser's downloads.** Every download of Chrome, Edge, Brave, Vivaldi, Chromium or Firefox can go to Downspout, also from sites with a login. In Chromium browsers the downloads page opens Downspout.
- **Finds what is on a page.** The button of the extension lists the videos, music, documents and archives of a page, and you take one or all. A small button lies on every video.
- **Loads videos in the quality you choose.** From best to 360p, or only the sound, also from pages that play them in pieces (HLS, DASH). [What that needs](#videos).
- **Keeps order.** A queue, a speed limit for all downloads together, hours in which it may download, and folders by kind of file.
- **Takes its place on the disk first.** A file that does not fit is refused before it begins, together with what the other downloads still need. What you remove gives its place back.
- **Shows how it is done, to those who ask.** **More details** has the server, its answer time, the average and the highest speed, and every connection by itself.
- **Checks the file.** Give it a SHA-256, and only the right file gets its name.
- **Works at night.** A download can begin at a time you choose, or all of them only in certain hours. When everything is finished, Downspout can quit, or put the computer to sleep or shut it down, with a minute to stop it.
- **Speaks your language.** English, Turkish, German and Spanish. It follows the system, and the settings can change it.
- **Works from the command line.** Scripts and AI assistants can download with it, also on a computer without a screen. [How](#command-line).
- **Adds many at once.** Paste any text with addresses in it. `part[01-12].rar` stands for twelve files.

There is no account, no advertising and no tracking. Downspout only talks to the servers that you download from, and to GitHub for the two programs that YouTube needs.

## How fast is it

### Beside Internet Download Manager

Internet Download Manager 6.43 with its own default settings and the others, on a Windows Server 2022 machine of GitHub, taking turns. Each number is the time from the start of the program until the file is there, the middle one of five runs for the first two files and of three for the others:

| File | Downspout | IDM | aria2, 16 connections | hf_transfer | curl, 1 connection | Times as fast as IDM |
| --- | --- | --- | --- | --- | --- | --- |
| pythonhosted.org, 16 MB | 0.23 s | 0.51 s | 0.58 s | 0.24 s | 0.18 s | 2.2 |
| dl.google.com, 78 MB | 0.40 s | 0.85 s | 2.06 s | 0.78 s | 0.40 s | 2.1 |
| cloud-images.ubuntu.com, 608 MB | 3.00 s | 7.89 s | 13.3 s | 6.39 s | 5.54 s | 2.6 |
| github.com, 1.07 GB | 1.74 s | 4.29 s | 30.9 s | 8.73 s | 2.95 s | 2.5 |
| releases.ubuntu.com, 4.08 GB | 7.42 s | 33.4 s | 103.7 s | 52.9 s | not measured | 4.5 |

For small files one connection is just as fast, or a little faster. aria2 was much slower on Windows than on Linux, so judge it by the next table.

When a file is there, the system still writes what it holds in memory. By this stricter measure the difference is smaller:

| Until the last byte is on the disk | Downspout | IDM | |
| --- | --- | --- | --- |
| 16 MB | 0.53 s | 0.86 s | 1.6 times |
| 78 MB | 1.22 s | 1.77 s | 1.5 times |
| 608 MB | 7.65 s | 12.97 s | 1.7 times |
| 1.07 GB | 10.0 s | 12.8 s | 1.3 times |
| 4.08 GB | 35.7 s | 59.1 s | 1.7 times |

All this says little about a slow home line, where the line itself decides.

### Beside aria2 and curl

From public servers on a data centre line, from the start of the program to its end. Each number is the middle one of five runs, or of three for the largest file. Downspout and aria2 took turns, and curl was measured earlier:

| File | Downspout, automatic | aria2, 16 connections | curl, 1 connection | Times as fast as aria2 |
| --- | --- | --- | --- | --- |
| releases.ubuntu.com, 4.08 GB | 7.9 s | 8.2 s | 44.0 s | 1.0 |
| repo.anaconda.com, 1.1 GB | 1.79 s | 2.23 s | 11.9 s | 1.2 |
| github.com, 1.07 GB | 1.90 s | 2.50 s | 11.1 s | 1.3 |
| cloud-images.ubuntu.com, 608 MB | 2.61 s | 3.44 s | 28.0 s | 1.3 |
| nodejs.org, 32 MB | 0.65 s | 0.93 s | 0.57 s | 1.4 |
| dl.google.com, 31 MB | 0.55 s | 0.88 s | 0.50 s | 1.6 |

The largest file came with 516 MB/s, and with 93 MB/s over one connection. There Downspout and aria2 are about even, because the line has no more to give. A small file from a fast server is there just as soon with one connection.

### What it takes from the computer

The 1.07 GB file from GitHub, with all processes of a program counted. The processor time is that of all cores together, and one and two cores stand for a small computer:

| | Downspout | aria2, 16 connections |
| --- | --- | --- |
| 4 cores: time | 2.0 s | 2.6 s |
| 4 cores: processor time | 1.04 s | 1.07 s |
| 4 cores: memory | 18 MB | 16 MB |
| 2 cores: time | 1.7 s | 2.8 s |
| 2 cores: processor time | 0.93 s | 1.05 s |
| 1 core: time | 1.8 s | 2.8 s |
| 1 core: processor time | 0.78 s | 0.99 s |

This is the command line. The window needs about 100 MB in all on Linux. While something downloads, its lower left corner shows what Downspout takes from the processor and the memory, and `downspout status` says the same.

### As a library

The engine is a library of its own, in `crates/engine`, with packages for Rust and Python (`nafru-downspout`) and for Node.js (`@nafru/downspout`) in `bindings/`. They are not published yet. A model of 988 MB from Hugging Face, the middle of five runs, with the command line of Downspout:

| | Time | Processor time | Memory |
| --- | --- | --- | --- |
| Downspout | 1.6 s | 0.9 s | 19 MB |
| hf_transfer 0.1.9 | 2.3 s | 2.1 s | 1340 MB |
| hf_xet 1.8.2, high performance | 2.5 s | 2.2 s | 780 MB |
| hf_xet 1.8.2 | 3.8 s | 2.5 s | 650 MB |

The times of hf_xet have about 0.35 seconds for the start of Python in them. It can also use pieces again that came with another file, which Downspout cannot.

### Videos in pieces

The best quality, picture and sound joined into one MP4, three runs each, taking turns. The other program is yt-dlp with ffmpeg:

| Video | Downspout | yt-dlp, 16 pieces at once | yt-dlp, as it comes |
| --- | --- | --- | --- |
| HLS, 108 MB | 2.3 s | 5.3 s | 28.9 s |
| DASH in whole files, 1.69 GB | 5.6 s | 18.9 s | 19.4 s |

### Many connections or one

Measured with `tests/speed.rs` from the start to the finished file:

| Server | 1 connection | 8 connections |
| --- | --- | --- |
| Test server that gives each connection 4 MB/s | 4.0 MB/s | 31.5 MB/s |
| cloud-images.ubuntu.com, 245 MB | 20.2 MB/s | 64.1 MB/s |
| nodejs.org, 32 MB | 66.9 MB/s | 39.6 MB/s |

More connections help when a server limits each one, or when it is far away. They cannot make a line faster than it is. The last row shows the other side: a small file from a fast server gains nothing. The numbers of the last two rows come from one run each, and all from one machine, so yours will differ.

```bash
cargo test --release --test speed -- --nocapture --test-threads=1
```

## Connect the browser

1. In Downspout open **Settings, Browsers** and choose **Connect my browsers**. On a Mac the browser opens its page for extensions. On Windows and Linux its address, `chrome://extensions`, is copied, and you paste it into the browser.
2. Turn on developer mode at the top right of that page, and drag the folder that Downspout shows onto it. The settings say when the extension is there. Firefox loads it at `about:debugging`, until it is closed.
3. Download as always. Every download comes to Downspout by itself. The button of the extension turns that off and on.

This is needed once. A browser only installs an extension without these steps when it comes from its store, and this one is not there yet.

A browser does not let an extension replace its downloads page. So the extension sees that the page opens, closes it and brings Downspout to the front. Private windows are left alone.

## Videos

Many pages play a video in hundreds of small pieces, and there is no file to load. Downspout reads the list of the pieces itself (HLS and DASH), loads them over many connections, and joins picture and sound into one MP4 without encoding anything anew. It needs no other program for that.

Play the video, press the button of the extension and choose a quality, or only the sound. Or paste the address of the list (`.m3u8` or `.mpd`) into Downspout.

Load only what you may: your own videos, free ones, or those whose owner and page allow it.

YouTube has no such list, and it changes again and again how its videos are found. The free program [yt-dlp](https://github.com/yt-dlp/yt-dlp) follows that, and [Deno](https://deno.com) runs the script of the page for it. You install nothing: Downspout loads both from their makers when it starts for the first time, about 85 MB, checks them, and looks for new versions once a day. They only find the files, and Downspout loads and joins them. The terms of YouTube forbid downloads that it does not offer itself.

Copy protection, streams that are still running, and videos made of several sections do not work. H.264, H.265, AV1 and AAC in MP4 pieces work, and H.264 with AAC in older ones. Anything else in older pieces becomes a `.ts` file.

## Command line

The same program takes commands. `downspout --help` shows all of them.

```bash
downspout look https://example.com/film.m3u8
downspout get https://example.com/film.m3u8 --quality 720 --folder ~/Films
downspout get https://example.com/big.iso --background --json
downspout wait 3 --seconds 60 --json
```

- `get` waits until the file is finished and prints where it is. `--background` prints the number of the download at once, and `wait`, `list`, `show`, `pause`, `resume`, `restart` and `remove` take that number.
- `downspout status` shows the speed, and what Downspout takes from the processor and the memory.
- `--json` prints JSON with names that stay the same. The exit code is 0 when everything worked, 1 when something failed or was paused, 2 for a wrong command, and 3 when the time of `--seconds` is over and the download goes on.
- With the window open, the downloads appear there. Without it, a program in the background loads them and ends by itself.

An AI assistant that may run commands needs no more than this sentence: "Use `downspout` to download files, and read `downspout --help` first."

On Linux and Windows `downspout` is there after the installation, on Windows in the next terminal you open. On a Mac, make a link once:

```bash
sudo mkdir -p /usr/local/bin && sudo ln -s /Applications/Downspout.app/Contents/MacOS/downspout /usr/local/bin/downspout
```

## What it does not do

- No FTP, BitTorrent or magnet links.
- Nothing with copy protection, and no live streams while they run.
- A download that begins by sending a form (POST) is asked for again as a plain address, and some servers refuse that. Turn the extension off for such a site.
- On Linux the computer may go to sleep during a download. It goes on afterwards.

## Build it

You need the Rust version in `rust-toolchain.toml`, which `rustup` installs by itself. macOS also needs Xcode, and Linux the packages in `.github/workflows/ci.yml`.

```bash
cargo run --release
```

`packaging/package.sh` and `packaging/installers.sh` make the `.dmg`, the setup program for Windows, the `.deb` and the `.tar.gz`.

## More

[Design](docs/DESIGN.md) | [Safety](docs/SAFETY.md) | [Contributing](docs/CONTRIBUTING.md) | [Changes](CHANGELOG.md) | [Security](SECURITY.md)

Apache-2.0, see [LICENSE](LICENSE). The window is made with [GPUI](https://www.gpui.rs).
