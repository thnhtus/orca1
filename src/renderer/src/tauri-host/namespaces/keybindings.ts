import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import { readInjectedPlatform } from '../injected'
import {
  buildKeybindingSnapshot,
  createEmptyDocument,
  resolveDefaultOverrides
} from '../../../../shared/keybindings/keybinding-document'
import { applyKeybindingOverride } from '../../../../shared/keybindings/keybinding-write'
import type { JsonObject } from '../../../../shared/keybindings/keybinding-document'
import type { KeybindingGlobalSettings } from '../../../../shared/keybindings/global-settings'
import type { KeybindingActionId } from '../../../../shared/keybindings/types'
import type { NamespaceRegistration } from '../namespace-registry'

type KeybindingsFileRead = {
  path: string
  exists: boolean
  document: JsonObject | null
  error?: string
}

type KeybindingSnapshot = Awaited<ReturnType<PreloadApi['keybindings']['get']>>

// The host only owns the file; snapshot semantics stay in shared TS so both hosts agree.
async function readKeybindingSnapshot(): Promise<KeybindingSnapshot> {
  const read = await hostCall<KeybindingsFileRead>('keybindings.get')
  return toKeybindingSnapshot(read)
}

async function toKeybindingSnapshot(read: KeybindingsFileRead): Promise<KeybindingSnapshot> {
  const settings = await hostCall<KeybindingGlobalSettings>('settings.get')
  return buildKeybindingSnapshot({
    path: read.path,
    platform: readTauriPlatformName(),
    exists: read.exists,
    document: read.document,
    error: read.error,
    defaultOverrides: resolveDefaultOverrides(readTauriPlatformName(), settings),
    // Why: an unreadable file must not silently drop the user's legacy overrides.
    fallbackOverrides: read.document ? {} : (settings.keybindings ?? {})
  })
}

function writeKeybindingDocument(document: JsonObject): Promise<KeybindingsFileRead> {
  return hostCall<KeybindingsFileRead>('keybindings.setDocument', { document })
}

async function ensureKeybindingFile(): Promise<KeybindingSnapshot> {
  const read = await hostCall<KeybindingsFileRead>('keybindings.get')
  if (read.exists) {
    return toKeybindingSnapshot(read)
  }
  return toKeybindingSnapshot(await writeKeybindingDocument(createEmptyDocument()))
}

async function writeKeybindingAction(args: {
  actionId: KeybindingActionId
  bindings: string[] | null
}): Promise<KeybindingSnapshot> {
  const read = await hostCall<KeybindingsFileRead>('keybindings.get')
  const settings = await hostCall<KeybindingGlobalSettings>('settings.get')
  const platform = readTauriPlatformName()
  const document = applyKeybindingOverride({
    document: read.document ?? null,
    platform,
    actionId: args.actionId,
    bindings: args.bindings,
    defaultOverrides: resolveDefaultOverrides(platform, settings),
    // Why: only an unreadable file needs the legacy overrides, same as the Electron host.
    fallbackOverrides: read.document ? {} : (settings.keybindings ?? {}),
    readError: read.error
  })
  return toKeybindingSnapshot(await writeKeybindingDocument(document))
}

function readTauriPlatformName(): NodeJS.Platform {
  return readInjectedPlatform().platform
}

async function openKeybindingsFile(): Promise<KeybindingSnapshot> {
  await ensureKeybindingFile()
  const read = await hostCall<KeybindingsFileRead>('keybindings.openFile')
  return toKeybindingSnapshot(read)
}

async function revealKeybindingsFile(): Promise<KeybindingSnapshot> {
  await ensureKeybindingFile()
  const read = await hostCall<KeybindingsFileRead>('keybindings.revealFile')
  return toKeybindingSnapshot(read)
}

const registration: NamespaceRegistration = {
  namespace: 'keybindings',
  members: {
    get: () => readKeybindingSnapshot(),
    reload: () => readKeybindingSnapshot(),
    ensureFile: () => ensureKeybindingFile(),
    setAction: (args: { actionId: KeybindingActionId; bindings: string[] | null }) =>
      writeKeybindingAction(args),
    openFile: () => openKeybindingsFile(),
    revealFile: () => revealKeybindingsFile(),
    onChanged: (listener: (snapshot: KeybindingSnapshot) => void) =>
      hostSubscribe<KeybindingsFileRead>('keybindings:changed', (read) => {
        void toKeybindingSnapshot(read).then(listener)
      })
  }
}

export default registration
