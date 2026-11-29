#!/usr/bin/env node
/**
 * Headless proof that the Tauri host boots the renderer and round-trips a typed command.
 *
 * Starts nothing itself: run `pnpm dev:web` first (or set ORCA_TAURI_SMOKE_URL for a
 * built dist). The window stays hidden; the result comes back through a Tauri command.
 */
import { spawn } from 'node:child_process'
import { existsSync } from 'node:fs'
import { join } from 'node:path'

const root = join(import.meta.dirname, '..')
const profile = process.argv.includes('--release') ? 'release' : 'debug'
const bin = join(root, 'target', profile, 'orca-tauri')

if (!existsSync(bin)) {
  console.error(
    `missing binary ${bin} — run: cargo build${profile === 'release' ? ' --release' : ''}`
  )
  process.exit(1)
}

const smokeMode = process.env.ORCA_TAURI_SMOKE || '1'
const child = spawn(bin, [], {
  env: { ...process.env, ORCA_TAURI_SMOKE: smokeMode },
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
