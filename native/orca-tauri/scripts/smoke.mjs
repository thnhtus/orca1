#!/usr/bin/env node
/**
 * Headless proof that the Tauri host boots the renderer and round-trips typed commands.
 *
 * Flags:
 *   --release  Run target/release/orca-tauri instead of target/debug/orca-tauri.
 *   --app      Boot the real desktop entry (index.html) instead of tauri-smoke.html.
 */
import { spawn } from 'node:child_process'
import { existsSync } from 'node:fs'
import { join } from 'node:path'

const root = join(import.meta.dirname, '..')
const profile = process.argv.includes('--release') ? 'release' : 'debug'
const binName = process.platform === 'win32' ? 'orca-tauri.exe' : 'orca-tauri'
const bin = join(root, 'target', profile, binName)

if (!existsSync(bin)) {
  console.error(
    `missing binary ${bin} — run: cargo build${profile === 'release' ? ' --release' : ''}`
  )
  process.exit(1)
}

const smokeMode = process.argv.includes('--app') ? 'app' : process.env.ORCA_TAURI_SMOKE || '1'
const child = spawn(bin, [], {
  env: { ...process.env, ORCA_TAURI_SMOKE: smokeMode, ORCA_BACKGROUND_LAUNCH: '1' },
  stdio: ['ignore', 'pipe', 'pipe']
})

let output = ''
let settled = false
const finish = (code) => {
  if (settled) {
    return
  }
  settled = true
  child.kill('SIGKILL')
  console.log(output.trim())
  process.exit(code)
}

const timer = setTimeout(() => {
  output += '\nSMOKE FAIL runner timeout (30s)'
  finish(1)
}, 30_000)

for (const stream of [child.stdout, child.stderr]) {
  stream.setEncoding('utf8')
  stream.on('data', (chunk) => {
    output += chunk
    const line = output
      .split('\n')
      .find((l) => l.startsWith('SMOKE OK') || l.startsWith('SMOKE FAIL'))
    if (!line) {
      return
    }
    clearTimeout(timer)
    finish(line.startsWith('SMOKE OK') ? 0 : 1)
  })
}

child.on('exit', (code) => {
  clearTimeout(timer)
  if (!settled) {
    output += `\nSMOKE FAIL host exited (${code})`
    finish(1)
  }
})
