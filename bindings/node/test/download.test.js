'use strict'
const assert = require('node:assert/strict')
const { createHash } = require('node:crypto')
const fs = require('node:fs')
const http = require('node:http')
const os = require('node:os')
const path = require('node:path')
const { after, before, beforeEach, test } = require('node:test')
const { download, DownloadError } = require('..')

const content = Buffer.from(Uint8Array.from({ length: 4_000_000 }, (_, place) => (place * 7) % 251))
const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'nafru-downspout-'))
let pause, sent, seen, url

const server = http.createServer(async (request, response) => {
  response.setMaxListeners(0)
  seen = request.headers
  if (request.url !== '/data.bin') return response.writeHead(404).end()
  const range = /^bytes=(\d+)-(\d*)$/.exec(request.headers.range ?? '')
  const first = Number(range?.[1] ?? 0)
  const last = Number(range?.[2] || content.length - 1)
  response.writeHead(range ? 206 : 200, {
    'Content-Length': last + 1 - first, ETag: '"one"',
    ...(range && { 'Content-Range': `bytes ${first}-${last}/${content.length}` }),
  })
  for (let place = first; place <= last && !response.destroyed; place += 65536) {
    const block = content.subarray(place, Math.min(place + 65536, last + 1))
    sent += block.length
    if (!response.write(block)) {
      await new Promise((resolve) => response.once('drain', resolve).once('close', resolve))
    }
    if (pause) await new Promise((resolve) => setTimeout(resolve, pause))
  }
  response.end()
})

before(async () => {
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))
  url = `http://127.0.0.1:${server.address().port}/data.bin`
})
beforeEach(() => { [pause, sent] = [0, 0] })
after(() => {
  server.close()
  server.closeAllConnections()
  fs.rmSync(folder, { recursive: true })
})

test('a file, its progress and its checksum', async () => {
  const told = []
  const file = path.join(folder, 'a.bin')
  const sha256 = createHash('sha256').update(content).digest('hex')
  const place = await download(new URL(url), file, {
    sha256, headers: { 'X-Test': 'yes' }, onProgress: (progress) => told.push(progress),
  })
  assert.equal(place, file)
  assert.ok(fs.readFileSync(file).equals(content))
  assert.equal(told.at(-1).received, content.length)
  assert.equal(seen['x-test'], 'yes')
})

test('a folder', async () => {
  const options = { folder: path.join(folder, 'all'), headers: new Headers({ a: 'b' }) }
  const names = [await download(url, options), await download(url, options)].map((file) => path.basename(file))
  assert.deepEqual(names, ['data.bin', 'data (1).bin'])
})

test('errors have a code', async () => {
  const file = path.join(folder, 'wrong.bin')
  await assert.rejects(download('no address', file), { code: 'ERR_DOWNLOAD_INVALID' })
  await assert.rejects(download(url, file, { connections: 99 }), { code: 'ERR_DOWNLOAD_INVALID' })
  await assert.rejects(download(url, file, { sha256: '0'.repeat(64) }), { code: 'ERR_DOWNLOAD_CHECKSUM' })
  await assert.rejects(download(`${url}x`, file), (error) => {
    return error instanceof DownloadError && error.code === 'ERR_DOWNLOAD_FAILED' && /404/.test(error.message)
  })
  await assert.rejects(download(url, file, { folder }), TypeError)
  assert.equal(fs.existsSync(file), false)
})

test('a stopped download goes on', async () => {
  const file = path.join(folder, 'stopped.bin')
  const control = new AbortController()
  pause = 50
  const onProgress = ({ received }) => { if (received > content.length / 4) control.abort() }
  await assert.rejects(download(url, file, { connections: 4, signal: control.signal, onProgress }), {
    name: 'AbortError',
  })
  assert.equal(fs.existsSync(file), false)
  ;[pause, sent] = [0, 0]
  await download(url, file)
  assert.ok(fs.readFileSync(file).equals(content))
  assert.ok(sent < content.length, `everything came again: ${sent}`)
})
