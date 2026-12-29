# Contributing

```bash
cargo fmt --check
cargo clippy --all-targets --features driver -- -D warnings
cargo test --features driver
```

- `src/engine/` downloads, and knows nothing of the window. `tests/engine.rs` runs it against a server that misbehaves on purpose, and `tests/speed.rs` measures it. `cargo test --test video -- --ignored` tries videos in pieces. Only this test needs ffmpeg, to make them and to judge the result, and python3.
- `src/engine/crew.rs` keeps every connection on one thread, which saves a third of the processor time. `src/usage.rs` measures what the program takes.
- `src/view/` is the window. Its tests click and type without a screen.
- `src/cli.rs` reads the commands, and `src/remote.rs` carries them to the program that has the downloads: the window, or one in the background. `tests/cli.rs` runs the real program. The fields of `--json` and the exit codes are a promise to scripts, so they only get additions. `src/console.rs` is the same for the terminals of Windows.
- `extension/` is the part in the browser, and `src/browser.rs` its other end.
- `src/words.txt` has every word of the window in every language, one column each. A test finds the ones that are missing.
- Comments say why, not what. `shortcut:` marks a simple solution, with its limit and when to replace it.
- After a change of the dependencies run `packaging/licenses.py`.
- The feature `driver` lets a script click in the running app. Release builds leave it out.
