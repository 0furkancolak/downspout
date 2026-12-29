# nafru-downspout

Downloads one file over several connections, fast and with little memory. Written in Rust, for Python from 3.9.

```sh
pip install nafru-downspout
```

```python
import downspout

file = downspout.download("https://example.com/model.bin", "model.bin")
```

With everything it can do:

```python
downspout.download(
    url,
    folder="downloads",                        # instead of a file: with the name that the server gives
    headers={"Authorization": "Bearer ..."},
    sha256="9f86d081...",                      # another file is an error, and is not kept
    connections=8,                             # without it, as many as make it faster
    limit=5_000_000,                           # bytes in a second
    progress=lambda p: print(p.received, p.size, p.speed),
)
```

In asyncio, where cancelling the task stops the download:

```python
await downspout.download_async(url, "model.bin")
```

With a handle, to look at it and to stop it:

```python
running = downspout.start(url, "model.bin")
running.progress()
running.stop()
running.wait()
```

- A download that was stopped goes on with the same call, when the server allows that. Until the file is whole it is called `model.bin.part`.
- A file is replaced once the new one is whole. In a folder nothing is replaced: a name that is taken gets a number.
- `DownloadError` is an `OSError`. `Stopped` and `ChecksumError` are kinds of it. Wrong choices are a `ValueError`.
- On Linux it works in a process that was forked, as `multiprocessing` and data loaders do it. On a Mac such a process gets an error, and `spawn`, the usual way of Python there, works.

## How fast

A file of 1.07 GB from GitHub on a data centre line with 4 cores, the middle of five runs. The memory is that of the whole process, with Python:

| | Time | Processor time | Memory |
| --- | --- | --- | --- |
| nafru-downspout | 2.0 s | 1.1 s | 72 MB |
| hf_transfer 0.1.9, 128 connections of 10 MB | 2.4 s | 2.4 s | 1270 MB |

One connection takes about 15 seconds there. Where a server gives each connection little, more than 32 of them are faster: a file of 608 MB from cloud-images.ubuntu.com took 2.6 seconds with the engine of this package, and 2.2 seconds with hf_transfer. On a line that one connection fills already there is little to win.
