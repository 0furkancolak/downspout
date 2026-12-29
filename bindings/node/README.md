# @nafru/downspout

Downloads one file over several connections, fast and with little memory. Written in Rust, for Node.js from 18.

```sh
npm install @nafru/downspout
```

```js
const { download } = require('@nafru/downspout')

const file = await download('https://example.com/model.bin', 'model.bin')
```

With everything it can do:

```js
const control = new AbortController()

await download(url, {
  folder: 'downloads',                        // instead of a file: with the name that the server gives
  headers: { Authorization: 'Bearer ...' },
  sha256: '9f86d081...',                      // another file is an error, and is not kept
  connections: 8,                             // without it, as many as make it faster
  limit: 5_000_000,                           // bytes in a second
  onProgress: ({ received, size, speed }) => console.log(received, size, speed),
  signal: control.signal,                     // stops it
})
```

- A download that was stopped goes on with the same call, when the server allows that. Until the file is whole it is called `model.bin.part`.
- A file is replaced once the new one is whole. In a folder nothing is replaced: a name that is taken gets a number.
- Errors are a `DownloadError` with a `code`: `ERR_DOWNLOAD_INVALID`, `ERR_DOWNLOAD_STOPPED`, `ERR_DOWNLOAD_CHECKSUM` or `ERR_DOWNLOAD_FAILED`.
- It has builds for Linux with glibc (x64, arm64), macOS (x64, arm64) and Windows (x64).
