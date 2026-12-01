import type { PreloadApi } from '../../../preload/api-types'
import {
  buildKeybindingSnapshot,
  createEmptyDocument,
  resolveDefaultOverrides
} from '../../../shared/keybindings/keybinding-document'
import { applyKeybindingOverride } from '../../../shared/keybindings/keybinding-write'
import type { JsonObject } from '../../../shared/keybindings/keybinding-document'
import type { KeybindingGlobalSettings } from '../../../shared/keybindings/global-settings'
import type { KeybindingActionId } from '../../../shared/keybindings/types'
import {
  createMergedNamespaceProxy,
  createUnmigratedNamespaceProxy,
  hostCall,
  resolveTauriInvoke
} from './host-call'
import { hostSubscribe } from './host-events'

type InjectedPlatform = ReturnType<PreloadApi['platform']['get']>

const PLATFORM_GLOBAL = '__ORCA_TAURI_PLATFORM__'
const SETTINGS_GLOBAL = '__ORCA_TAURI_SETTINGS__'

export function isTauriHost(target: Window = window): boolean {
  return resolveTauriInvoke(target) !== null
}

// Why: `platform.get` is synchronous in the preload contract, and Tauri has no sync IPC, so the
// host injects the resolved value as an init script before the page's own scripts run.
type InjectedGlobals = {
  [PLATFORM_GLOBAL]?: InjectedPlatform
  [SETTINGS_GLOBAL]?: Awaited<ReturnType<PreloadApi['settings']['get']>>
}

// Why: Tauri init scripts define these globals before renderer code runs and Window cannot express
// them; one cast here keeps every reader inside the typed map.
function readInjectedGlobal<K extends keyof InjectedGlobals>(
  target: Window,
  key: K
): InjectedGlobals[K] {
  // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: the Rust init script defines these globals before renderer modules load.
  return (target as unknown as InjectedGlobals)[key]
}

function readInjectedPlatform(target: Window): InjectedPlatform {
  const injected = readInjectedGlobal(target, PLATFORM_GLOBAL)
  if (!injected) {
    throw new Error(`Tauri host did not inject ${PLATFORM_GLOBAL}; cannot resolve platform.get()`)
  }
  return injected
}

// Why: `settings.getSync` must answer before the first paint (popout seeds its store with it), and
// Tauri has no sync IPC, so the host injects the row it read at window creation.
function readInjectedSettings(target: Window): Awaited<ReturnType<PreloadApi['settings']['get']>> {
  const injected = readInjectedGlobal(target, SETTINGS_GLOBAL)
  if (!injected) {
    throw new Error(
      `Tauri host did not inject ${SETTINGS_GLOBAL}; cannot resolve settings.getSync()`
    )
  }
  return injected
}

/** Only migrated namespaces are filled in; everything else rejects instead of returning a default. */
export function createTauriPreloadApi(target: Window = window): PreloadApi {
  const platform = readInjectedPlatform(target)
  const migrated: Partial<PreloadApi> = {
    platform: { get: () => platform },
    stats: {
      getSummary: () =>
        hostCall<Awaited<ReturnType<PreloadApi['stats']['getSummary']>>>('stats.getSummary')
    },
    // `settings.get`/`ui.get` return the persisted profile-state payload verbatim: the Electron
    // routes serve the same rows, so the Rust host must not re-derive or default them.
    settings: createMergedNamespaceProxy<PreloadApi['settings']>('settings', {
      get: () => hostCall<Awaited<ReturnType<PreloadApi['settings']['get']>>>('settings.get'),
      getSync: () => readInjectedSettings(target),
      onChanged: (listener) => hostSubscribe('settings:changed', listener)
    }),
    ui: createMergedNamespaceProxy<PreloadApi['ui']>('ui', {
      get: () => hostCall<Awaited<ReturnType<PreloadApi['ui']['get']>>>('ui.get'),
      onStateChanged: (listener) => hostSubscribe('ui:stateChanged', listener)
    }),
    orcaProfiles: createMergedNamespaceProxy<PreloadApi['orcaProfiles']>('orcaProfiles', {
      list: () =>
        hostCall<Awaited<ReturnType<PreloadApi['orcaProfiles']['list']>>>('orcaProfiles.list'),
      authStatus: () =>
        hostCall<Awaited<ReturnType<PreloadApi['orcaProfiles']['authStatus']>>>(
          'orcaProfiles.authStatus'
        )
    }),
    onboarding: createMergedNamespaceProxy<PreloadApi['onboarding']>('onboarding', {
      get: () => hostCall<Awaited<ReturnType<PreloadApi['onboarding']['get']>>>('onboarding.get')
    }),
    // The host owns the file (`~/.orca/keybindings.json`); parsing/snapshot logic stays in
    // src/shared/keybindings so the Electron and Tauri hosts cannot drift apart.
    keybindings: createMergedNamespaceProxy<PreloadApi['keybindings']>('keybindings', {
      get: () => readKeybindingSnapshot(),
      reload: () => readKeybindingSnapshot(),
      ensureFile: () => ensureKeybindingFile(),
      setAction: (args) => writeKeybindingAction(args)
    })
  }
  // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: every unmigrated namespace is handled by the proxy and migrated namespaces match PreloadApi.
  return new Proxy(migrated as PreloadApi, {
    get: (namespaceMap, namespace) => {
      if (typeof namespace === 'symbol') {
        return undefined
      }
      const migratedNamespace =
        // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: symbol keys returned above; remaining keys are PreloadApi namespace names.
        namespaceMap[namespace as keyof PreloadApi]
      return migratedNamespace ?? createUnmigratedNamespaceProxy(String(namespace))
    }
  })
}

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
  return window.api.platform.get().platform
}

export function installTauriPreloadApiIfPresent(target: Window = window): boolean {
  if (!isTauriHost(target)) {
    return false
  }
  target.api = createTauriPreloadApi(target)
  return true
}
