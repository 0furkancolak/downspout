<div align="center">

<img src="brand/logo/app-icon.svg" width="112" alt="Logo of Downspout">

<h1>Downspout</h1>

A free download manager for macOS, Windows and Linux. It loads a file over several connections, and goes on where it stopped.

English | [Türkçe](README.tr.md)

</div>

![The window of Downspout: a list of downloads, and the parts and the speed of the selected one](docs/downspout.png)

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
- **Adds many at once.** Paste any text with addresses in it. `part[01-12].rar` stands for twelve files.

There is no account, no advertising and no tracking. Downspout only talks to the servers that you download from.

## How fast is it

Files from public servers on a data centre line, two or three runs each, taking turns. The numbers are averages in MB/s:

| File | Downspout, automatic | aria2, 16 connections |
| --- | --- | --- |
| releases.ubuntu.com, 4.08 GB | 530 | 517 |
| repo.anaconda.com, 1.1 GB | 333 | 506 |
| cloud-images.ubuntu.com, 608 MB | 186 | 170 |
| nodejs.org, 32 MB | 76 | 40 |
| dl.google.com, 31 MB | 36 | 37 |

One connection of curl got 89 and 96 MB/s of the first file. So Downspout is much faster than one connection. Beside another good program that uses many, it depends on the server.

Against Internet Download Manager 6.43 with its own default settings, on a rented Windows Server 2022 machine, three rounds each, taking turns:

| File | Downspout, automatic | Internet Download Manager |
| --- | --- | --- |
| 4.08 GB | 265, 358 and 444 MB/s | 82, 76 and 72 MB/s |
| 608 MB | 203, 188 and 207 MB/s | 74, 92 and 90 MB/s |

The finished 4.08 GB file was there after 12 seconds on average, and after 53 with the other program. The system then still writes what it holds in memory. Until the last byte was on the disk it took 28 against 61 seconds, so 2.1 times as fast. For the smaller file it was 6 against 11 seconds. It says little about a slow home line, where the line itself decides.

Smaller files, measured with `tests/speed.rs` from the start to the finished file:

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

1. In Downspout open **Settings, Browsers** and choose **Connect my browsers**. The folder of the extension opens, and the address of the extensions page is copied.
2. Paste that address, `chrome://extensions`, into the browser, turn on developer mode and drag the folder onto the page. Firefox loads it at `about:debugging`, until it is closed.
3. Download as always. Every download comes to Downspout by itself. The button of the extension turns that off and on.

This is needed once. A browser only installs an extension without these steps when it comes from its store, and this one is not there yet.

A browser does not let an extension replace its downloads page. So the extension sees that the page opens, closes it and brings Downspout to the front. Private windows are left alone.

## Videos

Pages that play a video in pieces have no file to load. For them Downspout uses [yt-dlp](https://github.com/yt-dlp/yt-dlp), which knows many pages, YouTube among them, and [ffmpeg](https://ffmpeg.org), which joins picture and sound. They are free programs of others and do not come with Downspout: **Settings, Videos** shows which are there and installs the missing ones with winget or Homebrew, or gives you the command.

Open the page, press the button of the extension and choose a quality. Or paste the address into Downspout.

Load only what you may: your own videos, free ones, or those whose owner and page allow it. The terms of YouTube, for one, forbid downloads that it does not offer itself. Videos with copy protection do not work, and neither do those behind a login.

When such a page changes, it can take an update of yt-dlp until its videos load again.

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
