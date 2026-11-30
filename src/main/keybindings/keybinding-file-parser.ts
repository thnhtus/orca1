import { existsSync, mkdirSync, readFileSync, renameSync, unlinkSync, writeFileSync } from 'node:fs'
import { dirname } from 'node:path'
import {
  KEYBINDING_REASON_COPY,
  type KeybindingReasonCode
} from '../../shared/keybindings/keybinding-diagnostic-copy'
import {
  createEmptyDocument,
  isJsonObject,
  type JsonObject
} from '../../shared/keybindings/keybinding-document'

// Why: parsing is host-independent (shared), only file IO is Electron-specific; the Tauri host does
// the same IO in Rust and feeds the identical document into buildKeybindingSnapshot.
export {
  FILE_VERSION,
  buildKeybindingSnapshot,
  createEmptyDocument,
  isJsonObject,
  normalizeWriteBindingValue,
  parseBindingSection,
  parsePlatformOverrides,
  removeConflictingOverrides,
  type JsonObject
} from '../../shared/keybindings/keybinding-document'

export function readJsonDocument(path: string): {
  exists: boolean
  document: JsonObject | null
  error?: string
  errorCode?: KeybindingReasonCode
} {
  if (!existsSync(path)) {
    return { exists: false, document: createEmptyDocument() }
  }
  try {
    const parsed = JSON.parse(readFileSync(path, 'utf8')) as unknown
    if (!isJsonObject(parsed)) {
      return {
        exists: true,
        document: null,
        error: KEYBINDING_REASON_COPY.fileNotObject,
        errorCode: 'fileNotObject'
      }
    }
    return { exists: true, document: parsed }
  } catch (error) {
    return {
      exists: true,
      document: null,
      error: error instanceof Error ? error.message : String(error)
    }
  }
}

export function writeJsonDocument(path: string, document: JsonObject): void {
  mkdirSync(dirname(path), { recursive: true })
  const tempPath = `${path}.tmp`
  try {
    writeFileSync(tempPath, `${JSON.stringify(document, null, 2)}\n`, 'utf8')
    renameSync(tempPath, path)
  } catch (error) {
    try {
      if (existsSync(tempPath)) {
        unlinkSync(tempPath)
      }
    } catch {
      // Ignore cleanup failure; the original write error is more actionable.
    }
    throw error
  }
}
