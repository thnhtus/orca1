#!/usr/bin/env node
/** Launches Vite HMR and `cargo run` concurrently for Tauri desktop development. */
import { spawn } from 'node:child_process'
import http from 'node:http'
import { join } from 'node:path'

const repoRoot = join(import.meta.dirname, '..', '..', '..')
const port = Number(process.env.ORCA_TAURI_DEV_PORT || 5291)
const viteBin = join(
  repoRoot,
  'node_modules',
  '.bin',
  process.platform === 'win32' ? 'vite.cmd' : 'vite'
)

const vite = spawn(viteBin, ['--config', 'config/vite.tauri.config.ts'], {
  cwd: repoRoot,
  stdio: 'inherit',
  shell: process.platform === 'win32'
})

let hostProc = null
const shutdown = (code = 0) => {
  try {
    vite.kill('SIGTERM')
  } catch {
    // ignore
  }
  try {
    hostProc?.kill('SIGTERM')
  } catch {
    // ignore
  }
  process.exit(code)
}

process.on('SIGINT', () => shutdown(0))
process.on('SIGTERM', () => shutdown(0))
vite.on('exit', (code) => shutdown(code ?? 1))

const waitForVite = () =>
  new Promise((resolve) => {
    const check = () => {
      const req = http.get(`http://127.0.0.1:${port}`, () => {
        req.destroy()
        resolve()
      })
      req.on('error', () => {
        setTimeout(check, 300)
      })
    }
    check()
  })

await waitForVite()

hostProc = spawn('cargo', ['run', '--manifest-path', 'native/orca-tauri/Cargo.toml'], {
  cwd: repoRoot,
  stdio: 'inherit',
  env: { ...process.env, ORCA_TAURI_DEV_PORT: String(port), ORCA_TAURI_DEV_PARENT_SHUTDOWN: '1' }
})
hostProc.on('exit', (code) => shutdown(code ?? 0))
