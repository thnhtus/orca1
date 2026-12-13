import { findKeybindingConflicts } from './formatting'
import {
  getKeybindingDefinition,
  getKeybindingPlatform,
  getLegacySearchBindings,
  isKeybindingActionId,
  LEGACY_TAB_SWITCH_BINDINGS
} from './definitions'
import { resolveKeybindingOverrides } from './profile-defaults'
import {
  keybindingFileDiagnostic,
  keybindingValidationFailure,
  type KeybindingReasonCode
} from './keybinding-diagnostic-copy'
import {
  normalizeKeybindingArrayForAction,
  normalizeKeybindingListForAction
} from './normalization'
import type { KeybindingGlobalSettings } from './global-settings'
import type {
  KeybindingActionId,
  KeybindingFileDiagnostic,
  KeybindingFileSnapshot,
  KeybindingOverrides,
  KeybindingPlatform,
  KeybindingValidationResult
} from './types'

export type JsonObject = Record<string, unknown>

export const FILE_VERSION = 1
const PLATFORM_KEYS: readonly KeybindingPlatform[] = ['darwin', 'linux', 'win32']
const ROOT_KEYS = new Set(['$schema', 'version', 'keybindings', 'platforms', 'migrations'])

export function isJsonObject(value: unknown): value is JsonObject {
  return Boolean(value) && typeof value === 'object' && !Array.isArray(value)
}

export function createEmptyDocument(): JsonObject {
  return {
    version: FILE_VERSION,
    keybindings: {},
    platforms: {
      darwin: {},
      linux: {},
      win32: {}
    }
  }
}

function normalizeBindingValue(
  actionId: KeybindingActionId,
  value: unknown
): { ok: true; value: string[] } | Extract<KeybindingValidationResult, { ok: false }> {
  if (value === null || value === false) {
    return { ok: true, value: [] }
  }
  if (typeof value === 'string') {
    const normalized = normalizeKeybindingListForAction(actionId, value)
    return Array.isArray(normalized)
      ? { ok: true, value: normalized }
      : normalized.ok
        ? { ok: true, value: [normalized.value] }
        : normalized
  }
  if (Array.isArray(value)) {
    if (!value.every((item) => typeof item === 'string')) {
      return keybindingValidationFailure('invalidBindingValue')
    }
    const normalized = normalizeKeybindingArrayForAction(actionId, value)
    return Array.isArray(normalized)
      ? { ok: true, value: normalized }
      : normalized.ok
        ? { ok: true, value: [normalized.value] }
        : normalized
  }
  return keybindingValidationFailure('invalidBindingValue')
}

export function parseBindingSection(
  value: unknown,
  section: string,
  diagnostics: KeybindingFileDiagnostic[],
  options: { skipRootKeys?: boolean } = {}
): KeybindingOverrides {
  if (value === undefined) {
    return {}
  }
  if (!isJsonObject(value)) {
    diagnostics.push(
      keybindingFileDiagnostic({ severity: 'error', section }, 'sectionNotObject', { section })
    )
    return {}
  }

  const overrides: KeybindingOverrides = {}
  for (const [actionId, rawBinding] of Object.entries(value)) {
    if (options.skipRootKeys && ROOT_KEYS.has(actionId)) {
      continue
    }
    if (!isKeybindingActionId(actionId)) {
      diagnostics.push(
        keybindingFileDiagnostic({ severity: 'warning', section, actionId }, 'unknownAction', {
          actionId
        })
      )
      continue
    }
    const normalized = normalizeBindingValue(actionId, rawBinding)
    if (!normalized.ok) {
      diagnostics.push(
        keybindingFileDiagnostic(
          { severity: 'error', section, actionId },
          'shortcutIgnored',
          { actionId, reason: normalized.error },
          normalized.errorCode
        )
      )
      continue
    }
    overrides[actionId] = normalized.value
  }
  return overrides
}

export function parsePlatformOverrides(
  document: JsonObject,
  diagnostics: KeybindingFileDiagnostic[]
): Partial<Record<KeybindingPlatform, KeybindingOverrides>> {
  const rawPlatforms = document.platforms
  if (rawPlatforms === undefined) {
    return {}
  }
  if (!isJsonObject(rawPlatforms)) {
    diagnostics.push(
      keybindingFileDiagnostic({ severity: 'error', section: 'platforms' }, 'platformsNotObject')
    )
    return {}
  }

  const result: Partial<Record<KeybindingPlatform, KeybindingOverrides>> = {}
  for (const [platform, value] of Object.entries(rawPlatforms)) {
    if (!PLATFORM_KEYS.includes(platform as KeybindingPlatform)) {
      diagnostics.push(
        keybindingFileDiagnostic(
          { severity: 'warning', section: `platforms.${platform}` },
          'unknownPlatform',
          { platform }
        )
      )
      continue
    }
    result[platform as KeybindingPlatform] = parseBindingSection(
      value,
      `platforms.${platform}`,
      diagnostics
    )
  }
  return result
}

export function removeConflictingOverrides(
  platform: KeybindingPlatform,
  overrides: KeybindingOverrides,
  diagnostics: KeybindingFileDiagnostic[]
): KeybindingOverrides {
  let next = { ...overrides }
  for (let attempt = 0; attempt < 20; attempt++) {
    const conflicts = findKeybindingConflicts(platform, next)
    const conflictingOverrides = new Set<KeybindingActionId>()

    for (const conflict of conflicts) {
      for (const actionId of conflict.actionIds) {
        if (Object.hasOwn(next, actionId)) {
          conflictingOverrides.add(actionId)
        }
      }
    }

    if (conflictingOverrides.size === 0) {
      return next
    }

    next = { ...next }
    for (const actionId of conflictingOverrides) {
      delete next[actionId]
    }

    diagnostics.push(
      keybindingFileDiagnostic(
        { severity: 'error', actionIds: Array.from(conflictingOverrides) },
        'conflictingOverrides',
        {
          actions: Array.from(conflictingOverrides)
            .map((actionId) => getKeybindingDefinition(actionId)?.title ?? actionId)
            .join(', ')
        }
      )
    )
  }
  return next
}

export function normalizeWriteBindingValue(
  actionId: KeybindingActionId,
  value: unknown
): string[] | null {
  if (value === null) {
    return null
  }
  if (!Array.isArray(value) || !value.every((binding) => typeof binding === 'string')) {
    throw new Error('Use a string array or null.')
  }
  const normalized = normalizeKeybindingArrayForAction(actionId, value)
  if (!Array.isArray(normalized)) {
    throw new Error(normalized.ok ? 'Unable to parse shortcut.' : normalized.error)
  }
  return normalized
}

export type KeybindingSnapshotInput = {
  path: string
  platform: NodeJS.Platform
  exists: boolean
  document: JsonObject | null
  error?: string
  errorCode?: KeybindingReasonCode
  defaultOverrides: KeybindingOverrides
  fallbackOverrides: KeybindingOverrides
}

export function buildKeybindingSnapshot(input: KeybindingSnapshotInput): KeybindingFileSnapshot {
  const keybindingPlatform = getKeybindingPlatform(input.platform)
  const diagnostics: KeybindingFileDiagnostic[] = []

  if (!input.document) {
    return {
      path: input.path,
      platform: keybindingPlatform,
      exists: input.exists,
      defaultOverrides: input.defaultOverrides,
      overrides: resolveKeybindingOverrides(
        input.platform,
        input.fallbackOverrides,
        input.defaultOverrides
      ),
      commonOverrides: {},
      platformOverrides: {},
      diagnostics: [
        keybindingFileDiagnostic(
          { severity: 'error' },
          'readFailed',
          { reason: input.error ?? 'unknown error' },
          input.errorCode
        )
      ]
    }
  }

  const document = input.document
  const commonOverrides =
    document.keybindings === undefined
      ? parseBindingSection(document, 'root', diagnostics, { skipRootKeys: true })
      : parseBindingSection(document.keybindings, 'keybindings', diagnostics)
  const platformOverrides = parsePlatformOverrides(document, diagnostics)
  const mergedOverrides = {
    ...input.fallbackOverrides,
    ...commonOverrides,
    ...platformOverrides[keybindingPlatform]
  }
  const overrides = removeConflictingOverrides(
    keybindingPlatform,
    resolveKeybindingOverrides(input.platform, mergedOverrides, input.defaultOverrides),
    diagnostics
  )

  return {
    path: input.path,
    platform: keybindingPlatform,
    exists: input.exists,
    overrides,
    defaultOverrides: input.defaultOverrides,
    commonOverrides,
    platformOverrides,
    diagnostics
  }
}
/**
 * Profile-owned default overrides. Legacy profiles must keep the shortcuts they shipped with, and
 * this is derived on the host so the renderer never has to know the cohort flags.
 */
export function resolveDefaultOverrides(
  platform: NodeJS.Platform,
  globalSettings: KeybindingGlobalSettings | undefined
): KeybindingOverrides {
  const settings = globalSettings ?? {}
  const searchSeed =
    platform === 'darwin' ? settings.searchKeybindingSeed : settings.nonMacSearchKeybindingSeed
  return {
    ...(settings.tabSwitchKeybindingSeed === 'legacy' ? LEGACY_TAB_SWITCH_BINDINGS : {}),
    ...(searchSeed === 'legacy' ? getLegacySearchBindings(platform) : {})
  }
}
