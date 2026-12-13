import { existsSync } from 'node:fs'
import { join } from 'node:path'
import { buildKeybindingSnapshot } from '../../shared/keybindings/keybinding-document'
import {
  applyKeybindingOverride,
  assembleKeybindingDocument
} from '../../shared/keybindings/keybinding-write'
import type { KeybindingFileSnapshot, KeybindingOverrides } from '../../shared/keybindings/types'
import {
  createEmptyDocument,
  isJsonObject,
  readJsonDocument,
  writeJsonDocument,
  type JsonObject
} from './keybinding-file-parser'

export function getUserKeybindingsPath(homePath: string): string {
  return join(homePath, '.orca', 'keybindings.json')
}

export function readKeybindingFile(
  path: string,
  platform: NodeJS.Platform = process.platform,
  defaultOverrides: KeybindingOverrides = {},
  fallbackOverrides: KeybindingOverrides = {}
): KeybindingFileSnapshot {
  const readResult = readJsonDocument(path)
  return buildKeybindingSnapshot({
    path,
    platform,
    exists: readResult.exists,
    document: readResult.document,
    error: readResult.error,
    errorCode: readResult.errorCode,
    defaultOverrides,
    fallbackOverrides
  })
}

export function ensureKeybindingFile(path: string): void {
  if (existsSync(path)) {
    return
  }
  writeJsonDocument(path, createEmptyDocument())
}

export function migrateLegacyKeybindings(
  path: string,
  platform: NodeJS.Platform,
  legacyOverrides: KeybindingOverrides | undefined
): void {
  if (!legacyOverrides || Object.keys(legacyOverrides).length === 0) {
    return
  }
  const { document, exists } = readJsonDocument(path)
  if (!document) {
    throw new Error('Could not read keybindings file.')
  }
  const current = readKeybindingFile(path, platform)
  if (
    exists &&
    (!isJsonObject(document.migrations) ||
      document.migrations.legacySettings !== 'pending' ||
      current.diagnostics.length > 0 ||
      Object.keys(current.commonOverrides).length > 0 ||
      Object.values(current.platformOverrides).some((bindings) => Object.keys(bindings).length > 0))
  ) {
    return
  }
  writeKeybindingFile(
    path,
    platform,
    (document) =>
      assembleKeybindingDocument({
        document,
        platform,
        fallbackCommonOverrides: current.commonOverrides,
        mutateActivePlatform: (activePlatform) => {
          Object.assign(activePlatform, legacyOverrides)
        }
      }),
    {}
  )
}

// Migration and Settings writes share one read/assemble/write so they cannot drift apart.
function writeKeybindingFile(
  path: string,
  platform: NodeJS.Platform,
  assemble: (document: JsonObject, readError: string | undefined) => JsonObject,
  defaultOverrides: KeybindingOverrides = {}
): KeybindingFileSnapshot {
  const readResult = readJsonDocument(path)
  if (!readResult.document) {
    // Never overwrite an unreadable user-owned file; callers surface or retry the error.
    throw new Error(readResult.error ?? 'Could not read keybindings file.')
  }
  writeJsonDocument(path, assemble(readResult.document, readResult.error))
  return readKeybindingFile(path, platform, defaultOverrides)
}

export function writeKeybindingOverride(
  path: string,
  platform: NodeJS.Platform,
  actionId: string,
  bindings: unknown,
  defaultOverrides: KeybindingOverrides = {},
  fallbackOverrides: KeybindingOverrides = {}
): KeybindingFileSnapshot {
  return writeKeybindingFile(
    path,
    platform,
    (document, readError) =>
      applyKeybindingOverride({
        document,
        platform,
        actionId,
        bindings,
        defaultOverrides,
        fallbackOverrides,
        readError
      }),
    defaultOverrides
  )
}
