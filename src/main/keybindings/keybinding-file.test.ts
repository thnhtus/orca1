import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'
import { readKeybindingFile, writeKeybindingOverride } from './keybinding-file'

const dirs: string[] = []

function tempPath(): string {
  const dir = mkdtempSync(join(tmpdir(), 'orca-keybindings-'))
  dirs.push(dir)
  return join(dir, 'keybindings.json')
}

afterEach(() => {
  for (const dir of dirs.splice(0)) {
    rmSync(dir, { recursive: true, force: true })
  }
})

describe('writeKeybindingOverride', () => {
  it('writes the platform mask and resets it without touching common bindings', () => {
    const path = tempPath()
    writeFileSync(
      path,
      JSON.stringify({ version: 1, keybindings: { 'tab.newMarkdown': ['Mod+Alt+K'] } })
    )

    const written = writeKeybindingOverride(path, 'darwin', 'tab.newMarkdown', ['Mod+Shift+K'])
    expect(written.commonOverrides['tab.newMarkdown']).toEqual(['Mod+Alt+K'])
    expect(written.platformOverrides.darwin?.['tab.newMarkdown']).toEqual(['Mod+Shift+K'])

    const reset = writeKeybindingOverride(path, 'darwin', 'tab.newMarkdown', null)
    expect(reset.platformOverrides.darwin?.['tab.newMarkdown']).toBeUndefined()
    expect(reset.commonOverrides['tab.newMarkdown']).toEqual(['Mod+Alt+K'])
  })

  it('seeds legacy overrides into the platform mask only when nothing overrides them', () => {
    const path = tempPath()
    writeFileSync(path, JSON.stringify({ version: 1, keybindings: {}, platforms: {} }))

    const snapshot = writeKeybindingOverride(
      path,
      'darwin',
      'tab.newMarkdown',
      ['Mod+Shift+K'],
      {},
      {
        'zoom.reset': ['Mod+Alt+0']
      }
    )

    expect(snapshot.platformOverrides.darwin?.['zoom.reset']).toEqual(['Mod+Alt+0'])
    expect(snapshot.platformOverrides.darwin?.['tab.newMarkdown']).toEqual(['Mod+Shift+K'])
  })

  it('refuses to overwrite an unreadable file', () => {
    const path = tempPath()
    writeFileSync(path, 'not json')

    expect(() =>
      writeKeybindingOverride(path, 'darwin', 'tab.newMarkdown', ['Mod+Shift+K'])
    ).toThrow(/JSON Parse error|Could not read keybindings/)
    expect(readKeybindingFile(path, 'darwin').diagnostics.length).toBeGreaterThan(0)
  })
})
