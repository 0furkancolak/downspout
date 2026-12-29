# nafru-downspout

Downloads one file over several connections, fast and with little memory. It is the engine of the download manager Downspout.

```rust,no_run
use nafru_downspout::Download;

# fn main() -> Result<(), nafru_downspout::Error> {
let file = Download::new("https://example.com/big.iso").to_folder("downloads").run_blocking()?;
println!("{}", file.display());
# Ok(())
# }
```

`run` does the same in async code, with any runtime. `start` gives a `Running` to look at and to stop:

```rust,no_run
use std::time::Duration;
use nafru_downspout::Download;

# fn main() -> Result<(), nafru_downspout::Error> {
let running = Download::new("https://example.com/model.bin")
    .to_file("model.bin")
    .header("Authorization", "Bearer ...")
    .sha256("9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08")
    .start()?;
let file = loop {
    if let Some(result) = running.wait_timeout(Duration::from_secs(1)) {
        break result?;
    }
    let progress = running.progress();
    println!("{} of {:?}, {} bytes a second", progress.received, progress.size, progress.speed);
};
# Ok(())
# }
```

## What it does

- It finds out how many connections are worth it, up to 32, and gives the work of slow and silent ones to others.
- When an address ends like a large file, such as `.zip` or `.iso`, and has no `?`, it asks for up to eight pieces at once, before it knows the size. For a small file the server then answers a few questions with "no such piece". With `connections(1)` it asks once.
- Until a file is whole it is called `name.part`, with a small note beside it. When it was stopped, or the program ended, the same call goes on from there. That needs a server that sends parts and says which version of the file it has. Otherwise it begins anew.
- The whole place on the disk is taken before the first byte, so that a full disk is noticed at once.
- `to_file` replaces the file once the new one is whole. `to_folder` never replaces anything, and a name from a server never leaves the folder.
- `Authorization` and `Cookie` do not follow to another server. Other headers can follow a redirect, as with curl.
- Proxies come from the settings of the system and from `HTTPS_PROXY`.

## TLS

The feature `native-tls` is on by default and uses the TLS of the system, on Linux OpenSSL. For a program that needs no library of the system take `default-features = false, features = ["rustls"]`.

It works on Linux, macOS and Windows.
