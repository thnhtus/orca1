#!/usr/bin/env node
/** Cross-platform packaged build for native/orca-tauri (sets TAURI_CONFIG without shell syntax). */
import { spawnSync } from 'node:child_process'
import { join } from 'node:path'

const manifestPath = join(import.meta.dirname, '..', 'Cargo.toml')
const args = ['build', '--manifest-path', manifestPath]
if (process.argv.includes('--release')) {
  args.push('--release')
}

const result = spawnSync('cargo', args, {
  stdio: 'inherit',
  env: {
    ...process.env,
    TAURI_CONFIG: JSON.stringify({ build: { devUrl: null } })
  }
})

process.exit(result.status ?? 1)
