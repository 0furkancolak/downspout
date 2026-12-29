# Changes

## 0.1.1

- The app for the Mac is signed and notarized by Apple, so it opens without a detour through the settings
- On a Mac, one click opens the page for extensions in the browser, and the settings say when the extension is there
- The form for a new download only takes from the clipboard what leads to a file or a video, and no other text or page
- The sound of a YouTube video is always AAC when there is one, because many players are silent with the newer kinds
- In a process that was forked from one with downloads, the library gives an error on a Mac instead of ending the process
- The package for Debian and Ubuntu brings a font when there is none that the window can use

## 0.1.0

The first version.

- Downloads over up to 32 connections, as many as make it faster, with pause, resume and a new start after a crash
- Connections are used again instead of made anew, and one that is slow or silent is replaced, so the last part of a file does not drag
- Asks for as much at once as the distance to the server makes worthwhile, and follows a redirect only once
- The place on the disk is reserved before the first byte, and a file that does not fit is refused then
- Videos that pages play in pieces (HLS and DASH), in a chosen quality or only the sound, joined into one MP4 without any other program
- YouTube, with yt-dlp and Deno, which Downspout brings and keeps new by itself
- Queue, speed limit, hours, folders by kind, SHA-256
- An extension that hands the downloads of Chromium browsers and Firefox to the app, and finds the videos and files of a page
- A start time for each download, and quitting, sleep or shutdown when everything is finished
- More details for those who want them: the server, times, and every connection by itself
- What Downspout takes from the processor and the memory, in the window while it works and with `downspout status`
- On Windows, `downspout get --background` returns at once also to a program that reads its output
- Files that look large begin with several connections at once, and a server that refuses some of them still gives the file
- The engine as a library for Rust, Python and Node.js
- A command line for scripts and AI assistants, with JSON, that also works without a screen
- English, Turkish, German and Spanish
- Packages for macOS, Windows and Linux
