'use strict'

const system = `${process.platform}-${process.arch}`
let native
try {
  native = require(`./prebuilt/${system}.node`)
} catch (error) {
  throw new Error(`@nafru/downspout does not run on ${system}: ${error.message}`, { cause: error })
}

// How often the progress is told.
const STEP = 100

class DownloadError extends Error {
  constructor(error) {
    const [, code, text] = /^(ERR_DOWNLOAD_\w+): ([^]*)$/.exec(error.message) ?? [, 'ERR_DOWNLOAD_INVALID', error.message]
    super(text)
    this.name = 'DownloadError'
    this.code = code
  }
}

function attempt(work) {
  try {
    return work()
  } catch (error) {
    throw new DownloadError(error)
  }
}

async function download(url, file, options) {
  if (file !== null && typeof file === 'object' && !(file instanceof URL)) [file, options] = [undefined, file]
  const { folder, connections, headers, sha256, limit = 0, onProgress, signal } = options ?? {}
  if (file != null && folder != null) throw new TypeError('Give either file or folder')
  signal?.throwIfAborted()
  const lines = headers ? [...(typeof headers.entries === 'function' ? headers : Object.entries(headers))] : []
  const work = attempt(() => native.start(String(url), {
    file: file ?? undefined,
    folder: folder ?? undefined,
    connections: connections ?? undefined,
    headers: lines.map(([name, value]) => [String(name), String(value)]),
    sha256: sha256 ?? undefined,
    limit,
  }))
  const stop = () => work.stop()
  signal?.addEventListener('abort', stop, { once: true })
  try {
    let pause = 5
    for (;;) {
      const place = attempt(() => work.look())
      if (onProgress && (place != null || pause >= STEP)) onProgress(work.progress())
      if (place != null) return place
      await new Promise((resolve) => setTimeout(resolve, pause))
      // A small file is there soon, and a large one needs nobody who asks all the time.
      pause = Math.min(pause * 1.5, STEP)
    }
  } catch (error) {
    if (signal?.aborted && error.code === 'ERR_DOWNLOAD_STOPPED') throw signal.reason
    throw error
  } finally {
    signal?.removeEventListener('abort', stop)
    work.stop()
  }
}

module.exports = { download, DownloadError }
