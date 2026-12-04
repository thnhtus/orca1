import type { PreloadApi } from '../../../../preload/api-types'
import { resolveAiVaultSearchSettings } from '../../../../shared/ai-vault/search/ai-vault-search-settings'
import {
  computerAwakeSettingsForMode,
  normalizeComputerAwakeMode
} from '../../../../shared/app-lifecycle/computer-awake-mode'
import { normalizeAppIconId } from '../../../../shared/app-lifecycle/identity/app-icon'
import { normalizeUiLanguage } from '../../../../shared/i18n/ui-language'
import {
  normalizeMobilePairingCustomAddress,
  normalizeMobilePairingCustomAddresses
} from '../../../../shared/remote-runtime/pairing/mobile-pairing-custom-address'
import { sanitizeRendererSettingsUpdate } from '../../../../shared/settings/renderer-settings-update'
import { applyPRBotAuthorOverride } from '../../../../shared/source-control/review-comments/pr-bot-author-overrides'
import { normalizeTerminalCustomThemes } from '../../../../shared/terminal-themes/terminal-custom-themes'
import { normalizeTerminalLineHeight } from '../../../../shared/terminal/appearance/terminal-line-height-settings'
import { normalizeDesktopTerminalScrollbackRows } from '../../../../shared/terminal/replay/terminal-scrollback-policy'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import { readInjectedSettings } from '../injected'
import type { NamespaceRegistration } from '../namespace-registry'

type GlobalSettings = Awaited<ReturnType<PreloadApi['settings']['get']>>
type SettingsApi = PreloadApi['settings']

async function setSettings(args: Partial<GlobalSettings>): Promise<GlobalSettings> {
  const sanitizedArgs = sanitizeRendererSettingsUpdate(args)
  // Generic settings writers cannot change the server preference or trusted cwd allowlist.
  delete sanitizedArgs.activeRuntimeEnvironmentId
  delete sanitizedArgs.floatingTerminalTrustedCwds
  // Never weaken browser password reauth from true -> false without OS owner confirmation (D3.2).
  if (sanitizedArgs.browserPasswordsFillRequiresReauth === false) {
    delete sanitizedArgs.browserPasswordsFillRequiresReauth
  }

  if ('computerAwakeMode' in sanitizedArgs) {
    Object.assign(
      sanitizedArgs,
      computerAwakeSettingsForMode(
        normalizeComputerAwakeMode(
          sanitizedArgs.computerAwakeMode,
          sanitizedArgs.keepComputerAwakeWhileAgentsRun
        )
      )
    )
  } else if ('keepComputerAwakeWhileAgentsRun' in sanitizedArgs) {
    Object.assign(
      sanitizedArgs,
      computerAwakeSettingsForMode(sanitizedArgs.keepComputerAwakeWhileAgentsRun ? 'auto' : 'off')
    )
  }

  if ('appIcon' in args) {
    sanitizedArgs.appIcon = normalizeAppIconId(args.appIcon)
  }
  if ('aiVaultSearch' in args) {
    sanitizedArgs.aiVaultSearch = resolveAiVaultSearchSettings(args)
  }
  if ('terminalCustomThemes' in args) {
    sanitizedArgs.terminalCustomThemes = normalizeTerminalCustomThemes(args.terminalCustomThemes)
  }
  if ('terminalScrollbackRows' in args) {
    sanitizedArgs.terminalScrollbackRows = normalizeDesktopTerminalScrollbackRows(
      args.terminalScrollbackRows
    )
  }
  if ('terminalLineHeight' in args) {
    sanitizedArgs.terminalLineHeight = normalizeTerminalLineHeight(args.terminalLineHeight)
  }
  if ('uiLanguage' in args) {
    sanitizedArgs.uiLanguage = normalizeUiLanguage(args.uiLanguage)
  }
  if ('mobilePairingCustomAddress' in args) {
    sanitizedArgs.mobilePairingCustomAddress = normalizeMobilePairingCustomAddress(
      args.mobilePairingCustomAddress
    )
  }
  if ('mobilePairingCustomAddresses' in args) {
    sanitizedArgs.mobilePairingCustomAddresses = normalizeMobilePairingCustomAddresses(
      args.mobilePairingCustomAddresses
    )
  }

  const current = await hostCall<GlobalSettings>('settings.get')
  const nextSettings: GlobalSettings = {
    ...current,
    ...sanitizedArgs
  }
  return hostCall<GlobalSettings>('settings.setDocument', {
    settings: nextSettings,
    updates: sanitizedArgs
  })
}

async function updatePRBotAuthorOverride(args: {
  author: string
  isBot: boolean
}): Promise<GlobalSettings> {
  const current = await hostCall<GlobalSettings>('settings.get')
  const nextOverrides = applyPRBotAuthorOverride(
    current.prBotAuthorOverrides,
    args.author,
    args.isBot
  )
  const nextSettings: GlobalSettings = {
    ...current,
    prBotAuthorOverrides: nextOverrides
  }
  return hostCall<GlobalSettings>('settings.setDocument', {
    settings: nextSettings,
    updates: { prBotAuthorOverrides: nextOverrides }
  })
}

async function listFonts(): Promise<string[]> {
  const fonts = await hostCall<string[]>('settings.listFonts')
  return [...fonts].sort((left, right) => left.localeCompare(right))
}

// `settings.get`/`ui.get` return the persisted profile-state payload verbatim: the Electron
// routes serve the same rows, so the Rust host must not re-derive or default them.
const registration: NamespaceRegistration = {
  namespace: 'settings',
  members: {
    get: () => hostCall<GlobalSettings>('settings.get'),
    getSync: () => readInjectedSettings(),
    set: (args: Partial<GlobalSettings>) => setSettings(args),
    setActiveRuntimeEnvironmentPreference: (
      args: Parameters<SettingsApi['setActiveRuntimeEnvironmentPreference']>[0]
    ) => hostCall<GlobalSettings>('settings.setActiveRuntimeEnvironmentPreference', args),
    updatePRBotAuthorOverride: (args: { author: string; isBot: boolean }) =>
      updatePRBotAuthorOverride(args),
    listFonts: () => listFonts(),
    previewGhosttyImport: (
      source?: Parameters<SettingsApi['previewGhosttyImport']>[0]
    ): ReturnType<SettingsApi['previewGhosttyImport']> =>
      hostCall<Awaited<ReturnType<SettingsApi['previewGhosttyImport']>>>(
        'settings.previewGhosttyImport',
        source ?? null
      ),
    previewKittyImport: (
      source?: Parameters<SettingsApi['previewKittyImport']>[0]
    ): ReturnType<SettingsApi['previewKittyImport']> =>
      hostCall<Awaited<ReturnType<SettingsApi['previewKittyImport']>>>(
        'settings.previewKittyImport',
        source ?? null
      ),
    previewWarpThemeImport: (
      source: Parameters<SettingsApi['previewWarpThemeImport']>[0]
    ): ReturnType<SettingsApi['previewWarpThemeImport']> =>
      hostCall<Awaited<ReturnType<SettingsApi['previewWarpThemeImport']>>>(
        'settings.previewWarpThemeImport',
        source
      ),
    onChanged: (listener: (settings: unknown) => void) =>
      hostSubscribe('settings:changed', listener)
  }
}

export default registration
