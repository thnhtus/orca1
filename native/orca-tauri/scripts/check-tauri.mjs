#!/usr/bin/env node
/** Verifies Rust host formatting, clippy, unit tests, and TS hostCall contract. */
import { spawnSync } from 'node:child_process'
import { join } from 'node:path'

const repoRoot = join(import.meta.dirname, '..', '..', '..')
const manifestPath = 'native/orca-tauri/Cargo.toml'

const steps = [
  ['cargo', ['fmt', '--manifest-path', manifestPath, '--', '--check']],
  ['cargo', ['clippy', '--manifest-path', manifestPath, '--all-targets', '--', '-D', 'warnings']],
  ['cargo', ['test', '--manifest-path', manifestPath]],
  [
    join(repoRoot, 'node_modules', '.bin', process.platform === 'win32' ? 'vitest.cmd' : 'vitest'),
    [
      'run',
      '--config',
      'config/vitest.config.ts',
      'src/renderer/src/tauri-host/host-call-contract.test.ts',
      '--maxWorkers=2'
    ]
  ]
]

for (const [cmd, args] of steps) {
  const res = spawnSync(cmd, args, {
    cwd: repoRoot,
    stdio: 'inherit',
    shell: process.platform === 'win32' && cmd.endsWith('.cmd')
  })
  if (res.status !== 0) {
    process.exit(res.status ?? 1)
  }
}
