import type { PreloadApi } from '../../../preload/api-types'

const PLATFORM_GLOBAL = '__ORCA_TAURI_PLATFORM__'
const SETTINGS_GLOBAL = '__ORCA_TAURI_SETTINGS__'
const E2E_GLOBAL = '__ORCA_TAURI_E2E__'

export type InjectedPlatform = ReturnType<PreloadApi['platform']['get']>
export type InjectedSettings = Awaited<ReturnType<PreloadApi['settings']['get']>>
export type InjectedE2EEnv = {
  headless: boolean
  userDataDir: string | null
  terminalParkingDelayMs: number | null
  terminalRetentionLimit: number | null
}

type InjectedGlobals = {
  [PLATFORM_GLOBAL]?: InjectedPlatform
  [SETTINGS_GLOBAL]?: InjectedSettings
  [E2E_GLOBAL]?: InjectedE2EEnv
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

// Why: `platform.get` is synchronous in the preload contract and Tauri has no sync IPC, so the
// host injects the resolved value as an init script before the page's own scripts run.
export function readInjectedPlatform(target: Window = window): InjectedPlatform {
  const injected = readInjectedGlobal(target, PLATFORM_GLOBAL)
  if (!injected) {
    throw new Error(`Tauri host did not inject ${PLATFORM_GLOBAL}; cannot resolve platform.get()`)
  }
  return injected
}

// Why: `settings.getSync` must answer before the first paint (popout seeds its store with it), and
// Tauri has no sync IPC, so the host injects the row it read at window creation.
export function readInjectedSettings(target: Window = window): InjectedSettings {
  const injected = readInjectedGlobal(target, SETTINGS_GLOBAL)
  if (!injected) {
    throw new Error(
      `Tauri host did not inject ${SETTINGS_GLOBAL}; cannot resolve settings.getSync()`
    )
  }
  return injected
}

export function readInjectedE2EEnv(target: Window = window): InjectedE2EEnv {
  const injected = readInjectedGlobal(target, E2E_GLOBAL)
  if (!injected) {
    throw new Error(`Tauri host did not inject ${E2E_GLOBAL}; cannot resolve e2e.getConfig()`)
  }
  return injected
}
