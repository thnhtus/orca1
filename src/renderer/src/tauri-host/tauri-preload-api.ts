import type { PreloadApi } from '../../../preload/api-types'
import {
  createMergedNamespaceProxy,
  createUnmigratedNamespaceProxy,
  hostCall,
  resolveTauriInvoke
} from './host-call'
import { hostSubscribe } from './host-events'

type InjectedPlatform = ReturnType<PreloadApi['platform']['get']>

const PLATFORM_GLOBAL = '__ORCA_TAURI_PLATFORM__'

export function isTauriHost(target: Window = window): boolean {
  return resolveTauriInvoke(target) !== null
}

// Why: `platform.get` is synchronous in the preload contract, and Tauri has no sync IPC, so the
// host injects the resolved value as an init script before the page's own scripts run.
function readInjectedPlatform(target: Window): InjectedPlatform {
  // SAFETY: Tauri init scripts define this global before renderer code runs; its type is not
  // expressible on Window, so the read is asserted and validated by the caller's contract.
  // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: the Rust init script sets this global before loading renderer modules.
  // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: the Tauri init script sets this global before loading renderer modules.
  const injected = (target as unknown as Record<string, InjectedPlatform | undefined>)[
    PLATFORM_GLOBAL
  ]
  if (!injected) {
    throw new Error(`Tauri host did not inject ${PLATFORM_GLOBAL}; cannot resolve platform.get()`)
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
      onChanged: (listener) => hostSubscribe('settings:changed', listener)
    }),
    ui: createMergedNamespaceProxy<PreloadApi['ui']>('ui', {
      get: () => hostCall<Awaited<ReturnType<PreloadApi['ui']['get']>>>('ui.get'),
      onStateChanged: (listener) => hostSubscribe('ui:stateChanged', listener)
    }),
    onboarding: createMergedNamespaceProxy<PreloadApi['onboarding']>('onboarding', {
      get: () => hostCall<Awaited<ReturnType<PreloadApi['onboarding']['get']>>>('onboarding.get')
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

export function installTauriPreloadApiIfPresent(target: Window = window): boolean {
  if (!isTauriHost(target)) {
    return false
  }
  target.api = createTauriPreloadApi(target)
  return true
}
