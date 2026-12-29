// Builds the part in Rust and puts it where index.js looks for it. `node build.js <target>` builds for another system.
// With `x86_64-unknown-linux-gnu.2.28` it runs from that glibc on, and needs cargo-zigbuild.
'use strict'
const { execFileSync } = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')

const names = {
  'x86_64-unknown-linux-gnu': 'linux-x64',
  'aarch64-unknown-linux-gnu': 'linux-arm64',
  'x86_64-apple-darwin': 'darwin-x64',
  'aarch64-apple-darwin': 'darwin-arm64',
  'x86_64-pc-windows-msvc': 'win32-x64',
}
const target = process.argv[2]
const glibc = /\.\d+\.\d+$/
const name = target ? names[target.replace(glibc, '')] : `${process.platform}-${process.arch}`
if (!name) throw new Error(`Nobody knows the target ${target}`)
const choice = target ? ['--target', target] : []
const options = [glibc.test(target) ? 'zigbuild' : 'build', '--release', '--locked', '--message-format=json-render-diagnostics', ...choice]
const text = execFileSync('cargo', options, {
  cwd: __dirname, stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 1 << 28,
}).toString()
const built = text.split('\n').filter(Boolean).map((line) => JSON.parse(line))
  .filter((message) => message.reason === 'compiler-artifact' && message.target.name === 'nafru_downspout_node')
const library = built.flatMap((message) => message.filenames).find((file) => /\.(so|dylib|dll)$/.test(file))
fs.mkdirSync(path.join(__dirname, 'prebuilt'), { recursive: true })
const place = path.join(__dirname, 'prebuilt', `${name}.node`)
fs.copyFileSync(library, place)
console.log(place)
