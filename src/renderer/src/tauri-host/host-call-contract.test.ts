import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'

// The renderer and the Rust host agree by string method name. A typo on either side only shows up
// as "not migrated" at runtime, so this test pins the two lists to each other.
const repoRoot = join(import.meta.dirname, '../../../..')
const domainsDir = join(repoRoot, 'native/orca-tauri/src/domains')
const namespacesDir = join(repoRoot, 'src/renderer/src/tauri-host/namespaces')

function readFile(path: string): string {
  return readFileSync(path, 'utf8')
}

/** Methods registered in every `pub const ROUTES` block under `native/orca-tauri/src/domains`. */
function rustRouteMethods(): Set<string> {
  const methods = new Set<string>()
  for (const file of readdirSync(domainsDir)) {
    if (!file.endsWith('.rs')) {
      continue
    }
    const source = readFile(join(domainsDir, file))
    const routesStart = source.indexOf('pub const ROUTES')
    if (routesStart === -1) {
      continue
    }
    const blockEnd = source.indexOf('];', routesStart)
    const block = blockEnd === -1 ? source.slice(routesStart) : source.slice(routesStart, blockEnd)
    for (const match of block.matchAll(/"([a-zA-Z0-9]+\.[a-zA-Z0-9]+)"/g)) {
      methods.add(match[1])
    }
  }
  return methods
}

/** Namespaces the renderer registers through `import.meta.glob('./namespaces/*.ts')`. */
function rendererNamespaces(): Map<string, string[]> {
  const namespaces = new Map<string, string[]>()
  for (const file of readdirSync(namespacesDir)) {
    if (!file.endsWith('.ts') || file.endsWith('.test.ts')) {
      continue
    }
    const source = readFile(join(namespacesDir, file))
    const namespace = /namespace:\s*'([^']+)'/.exec(source)?.[1]
    if (!namespace) {
      continue
    }
    const methods = [...source.matchAll(/hostCall\b[^(]*\(\s*'([a-zA-Z0-9]+\.[a-zA-Z0-9]+)'/g)].map(
      (match) => match[1]
    )
    namespaces.set(namespace, [...new Set(methods)])
  }
  return namespaces
}

const apiTypesPath = join(repoRoot, 'src/preload/api-types.ts')

function preloadApiKeys(): Set<string> {
  const source = readFile(apiTypesPath)
  const start = source.indexOf('export type PreloadApi = {')
  const end = source.indexOf('\n}', start)
  const block = source.slice(start + 'export type PreloadApi = {'.length, end)
  const keys = new Set<string>()
  let depth = 0
  for (const line of block.split('\n')) {
    const trimmed = line.trim()
    if (
      depth === 0 &&
      trimmed &&
      !trimmed.startsWith('//') &&
      !trimmed.startsWith('/*') &&
      !trimmed.startsWith('*')
    ) {
      const match = /^([a-zA-Z0-9_]+)\??\s*:/.exec(trimmed)
      if (match) {
        keys.add(match[1])
      }
    }
    depth += (line.match(/\{/g)?.length ?? 0) - (line.match(/\}/g)?.length ?? 0)
  }
  return keys
}

describe('tauri host_call contract', () => {
  it('calls only methods the Rust host registers', () => {
    const routes = rustRouteMethods()
    const missing = [...rendererNamespaces()]
      .flatMap(([, methods]) => methods)
      .filter((method) => !routes.has(method))
    expect(missing).toEqual([])
  })

  it('registers a renderer namespace for every Rust route prefix', () => {
    const namespaces = rendererNamespaces()
    const orphans = [...rustRouteMethods()]
      .map((method) => method.split('.')[0])
      .filter((prefix) => !namespaces.has(prefix))
    expect([...new Set(orphans)]).toEqual([])
  })

  it('registers only valid top-level PreloadApi namespace keys', () => {
    const validKeys = preloadApiKeys()
    expect(validKeys.size).toBeGreaterThan(0)
    const unknown = [...rendererNamespaces().keys()].filter((ns) => !validKeys.has(ns))
    expect(unknown).toEqual([])
  })
})
