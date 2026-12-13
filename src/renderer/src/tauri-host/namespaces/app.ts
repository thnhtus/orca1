import type { AppApi } from '../../../../preload/api/app-api'
import { detectUiLanguage } from '../../../../shared/i18n/ui-locale'
import { capturedDigitRowChordsFromSymbolicHotkeysJson } from '../../../../shared/keybindings/macos-symbolic-hotkeys'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

let pendingBeforeUnloadSync: Promise<void> | null = null

const members = {
  getSystemLanguageDetection: async (browserPreferences) => {
    const nativeLocales = await hostCall<string[]>('app.getSystemLocales')
    if (nativeLocales.length > 0) {
      return detectUiLanguage(nativeLocales, 'native')
    }
    return detectUiLanguage(browserPreferences ?? [], 'browser-fallback')
  },
  isProfileStateSaveDelayed: () => hostCall('app.isProfileStateSaveDelayed'),
  onProfileStateSaveDelayChanged: (callback) =>
    hostSubscribe('app:profileStateSaveDelayChanged', callback),
  getIdentity: () => hostCall('app.getIdentity'),
  getWindowsAdministratorStatus: () => hostCall('app.getWindowsAdministratorStatus'),
  getMacosUpgradeSupport: (minimumMacosVersion) =>
    hostCall('app.getMacosUpgradeSupport', minimumMacosVersion),
  restartAsAdministrator: () => hostCall('app.restartAsAdministrator'),
  getFeatureWallAssetBaseUrl: () => hostCall('app.getFeatureWallAssetBaseUrl'),
  setWindowMaterialSuppressed: (suppressed) =>
    hostCall('app.setWindowMaterialSuppressed', suppressed),
  relaunch: () => hostCall('app.relaunch'),
  restart: () => hostCall('app.restart'),
  quit: () => hostCall('app.quit'),
  reload: () => hostCall('app.reload'),
  stageBeforeUnloadSync: (args) => {
    pendingBeforeUnloadSync = hostCall<void>('app.stageBeforeUnloadSync', args)
    void pendingBeforeUnloadSync.catch(() => {
      // Surfacing occurs in awaitBeforeUnloadCheckpoint.
    })
  },
  awaitBeforeUnloadCheckpoint: async () => {
    const pending = pendingBeforeUnloadSync
    pendingBeforeUnloadSync = null
    if (pending) {
      await pending
    }
    await hostCall<void>('app.awaitBeforeUnloadCheckpoint')
  },
  awaitFirstWindowStartupServices: () => hostCall('app.awaitFirstWindowStartupServices'),
  awaitGitEnvironmentStartupBarrier: () => hostCall('app.awaitGitEnvironmentStartupBarrier'),
  prepareTerminalStartupRestoration: () => hostCall('app.prepareTerminalStartupRestoration'),
  holdsStructuredAgentSessions: () => hostCall('app.holdsStructuredAgentSessions'),
  onStructuredAgentSessionsHeldChanged: (callback) =>
    hostSubscribe('app:structuredAgentSessionsHeldChanged', callback),
  recoverLegacyWorkerTerminalsForRendererStartup: (options) =>
    hostCall('app.recoverLegacyWorkerTerminalsForRendererStartup', options),
  startupDiagnostic: (event, details) => hostCall('app.startupDiagnostic', { event, details }),
  getKeyboardInputSourceId: () => hostCall('app.getKeyboardInputSourceId'),
  getMacCapturedDigitRowChords: async () => {
    const json = await hostCall<unknown>('app.getMacSymbolicHotkeysJson')
    return capturedDigitRowChordsFromSymbolicHotkeysJson(json)
  },
  getKeyboardLayoutSnapshot: () => hostCall('app.getKeyboardLayoutSnapshot'),
  onKeyboardLayoutChanged: (callback) => hostSubscribe('app:keyboardLayoutChanged', callback),
  getFloatingTerminalCwd: (args) => hostCall('app.getFloatingTerminalCwd', args),
  getFloatingMarkdownDirectory: () => hostCall('app.getFloatingMarkdownDirectory'),
  pickFloatingMarkdownDocument: () => hostCall('app.pickFloatingMarkdownDocument'),
  pickFloatingWorkspaceDirectory: () => hostCall('app.pickFloatingWorkspaceDirectory'),
  writeTerminalRenderDesyncEvidence: (args) =>
    hostCall('app.writeTerminalRenderDesyncEvidence', args)
} satisfies Required<AppApi>

const registration: NamespaceRegistration = {
  namespace: 'app',
  members,
  // Read-only: identity is derived from env + build profile, no user data touched.
  smoke: async () => {
    const identity = await members.getIdentity()
    return { identityName: identity.name, identityIsDev: identity.isDev }
  }
}

export default registration
