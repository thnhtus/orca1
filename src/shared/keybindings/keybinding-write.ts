import { findKeybindingConflicts, formatKeybindingList } from './formatting'
import { getKeybindingPlatform, isKeybindingActionId } from './definitions'
import { getKeybindingResetBindings, resolveKeybindingOverrides } from './profile-defaults'
import {
  FILE_VERSION,
  isJsonObject,
  normalizeWriteBindingValue,
  parseBindingSection,
  parsePlatformOverrides
} from './keybinding-document'
import type { JsonObject } from './keybinding-document'
import type { KeybindingActionId, KeybindingFileDiagnostic, KeybindingOverrides } from './types'

export type KeybindingDocumentWrite = {
  document: JsonObject
  platform: NodeJS.Platform
  fallbackCommonOverrides?: KeybindingOverrides
  mutateActivePlatform: (activePlatform: JsonObject) => void
}

/**
 * Assemble the on-disk document for any write. Shared so the Electron and Tauri hosts cannot drift
 * apart: both feed the same user file.
 */
export function assembleKeybindingDocument(input: KeybindingDocumentWrite): JsonObject {
  const keybindingPlatform = getKeybindingPlatform(input.platform)
  const document = { ...input.document }
  const common = isJsonObject(document.keybindings)
    ? { ...document.keybindings }
    : { ...input.fallbackCommonOverrides }
  for (const rootKey of Object.keys(document)) {
    if (isKeybindingActionId(rootKey)) {
      delete document[rootKey]
    }
  }
  const platforms = isJsonObject(document.platforms) ? { ...document.platforms } : {}
  const activePlatform = isJsonObject(platforms[keybindingPlatform])
    ? { ...(platforms[keybindingPlatform] as JsonObject) }
    : {}
  input.mutateActivePlatform(activePlatform)
  document.migrations = {
    ...(isJsonObject(document.migrations) ? document.migrations : {}),
    legacySettings: 'done'
  }
  document.version = FILE_VERSION
  document.keybindings = common
  document.platforms = {
    ...platforms,
    darwin: isJsonObject(platforms.darwin) ? platforms.darwin : {},
    linux: isJsonObject(platforms.linux) ? platforms.linux : {},
    win32: isJsonObject(platforms.win32) ? platforms.win32 : {},
    [keybindingPlatform]: activePlatform
  }
  return document
}

export type KeybindingOverrideWrite = {
  document: JsonObject | null
  platform: NodeJS.Platform
  actionId: string
  bindings: unknown
  defaultOverrides?: KeybindingOverrides
  fallbackOverrides?: KeybindingOverrides
  readError?: string
}

/** Returns the next document for a shortcut write; throws with the user-facing reason. */
export function applyKeybindingOverride(input: KeybindingOverrideWrite): JsonObject {
  // Never overwrite an unreadable user-owned file; callers surface or retry the error.
  if (!input.document) {
    throw new Error(input.readError ?? 'Could not read keybindings file.')
  }
  if (!isKeybindingActionId(input.actionId)) {
    throw new Error(`Unknown keybinding action "${input.actionId}".`)
  }
  const actionId = input.actionId
  const defaultOverrides = input.defaultOverrides ?? {}
  const fallbackOverrides = input.fallbackOverrides ?? {}
  const keybindingPlatform = getKeybindingPlatform(input.platform)
  const diagnostics: KeybindingFileDiagnostic[] = []
  const commonOverrides =
    input.document.keybindings === undefined
      ? parseBindingSection(input.document, 'root', diagnostics, { skipRootKeys: true })
      : parseBindingSection(input.document.keybindings, 'keybindings', diagnostics)
  const platformOverrides = parsePlatformOverrides(input.document, diagnostics)
  const normalizedBindings =
    input.bindings === null
      ? getKeybindingResetBindings(actionId, input.platform, commonOverrides)
      : normalizeWriteBindingValue(actionId, input.bindings)
  const candidateOverrides = {
    ...fallbackOverrides,
    ...commonOverrides,
    ...platformOverrides[keybindingPlatform]
  }
  if (normalizedBindings === null) {
    const common = commonOverrides[actionId]
    if (common) {
      candidateOverrides[actionId] = common
    } else {
      delete candidateOverrides[actionId]
    }
  } else {
    candidateOverrides[actionId] = normalizedBindings
  }
  const blockingConflict = findKeybindingConflicts(
    keybindingPlatform,
    resolveKeybindingOverrides(input.platform, candidateOverrides, defaultOverrides),
    { includeMainProcessInterception: true }
  ).find((conflict) => conflict.actionIds.includes(actionId))
  if (blockingConflict) {
    throw new Error(
      `${formatKeybindingList([blockingConflict.binding], keybindingPlatform)} conflicts with another shortcut.`
    )
  }

  return assembleKeybindingDocument({
    document: input.document,
    platform: input.platform,
    fallbackCommonOverrides: commonOverrides,
    mutateActivePlatform: (activePlatform) => {
      for (const [fallbackAction, fallbackBindings] of Object.entries(fallbackOverrides)) {
        if (
          !Object.hasOwn(commonOverrides, fallbackAction) &&
          !Object.hasOwn(activePlatform, fallbackAction)
        ) {
          activePlatform[fallbackAction] = fallbackBindings
        }
      }
      if (normalizedBindings === null) {
        // Reset only the platform mask; common bindings may be intentional on other OSes.
        delete activePlatform[actionId]
      } else {
        activePlatform[actionId] = normalizedBindings
      }
    }
  })
}

export function isKeybindingActionIdString(value: unknown): value is KeybindingActionId {
  return typeof value === 'string' && isKeybindingActionId(value)
}
