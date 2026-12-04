import {
  createMergedNamespaceProxy,
  createUnmigratedNamespaceProxy,
  requireTauriInvoke
} from './host-call'
import { hostSubscribe, awaitHostEventRegistration } from './host-events'
import { namespaceRegistrations } from './namespace-registry'
import { installTauriPreloadApiIfPresent } from './tauri-preload-api'

// Why: this page exists only to prove the renderer bridge against the real host, so it reports
// through a Tauri command that prints and exits instead of rendering anything.
async function run(): Promise<void> {
  const invoke = requireTauriInvoke()
  const report = (status: string, detail: string): Promise<unknown> =>
    invoke('host_smoke_report', { status, detail })

  try {
    if (!installTauriPreloadApiIfPresent()) {
      throw new Error('installTauriPreloadApiIfPresent() returned false on the Tauri page')
    }
    const platform = window.api.platform.get()
    if (!platform.platform || platform.windowMaterial !== 'off') {
      throw new Error(`window.api.platform.get(): ${JSON.stringify(platform)}`)
    }
    const stats = await window.api.stats.getSummary()
    if (typeof stats.totalAgentsSpawned !== 'number') {
      throw new Error(`window.api.stats.getSummary(): ${JSON.stringify(stats)}`)
    }
    const settings = await window.api.settings.get()
    if (typeof settings.workspaceDir !== 'string') {
      throw new Error(`window.api.settings.get(): ${JSON.stringify(settings).slice(0, 200)}`)
    }
    const ui = await window.api.ui.get()
    if (typeof ui.activeView !== 'string') {
      throw new Error(`window.api.ui.get(): ${JSON.stringify(ui).slice(0, 200)}`)
    }
    const onboarding = await window.api.onboarding.get()
    if (
      typeof onboarding.flowVersion !== 'number' ||
      typeof onboarding.lastCompletedStep !== 'number' ||
      typeof onboarding.checklist !== 'object'
    ) {
      throw new Error(`window.api.onboarding.get(): ${JSON.stringify(onboarding).slice(0, 200)}`)
    }
    const onboardingTipVariant = await window.api.onboarding.getChatUiLaunchTipVariant()
    if (
      onboardingTipVariant !== 'none' &&
      onboardingTipVariant !== 'chat-ui-off' &&
      onboardingTipVariant !== 'chat-ui-on'
    ) {
      throw new Error(`onboarding.getChatUiLaunchTipVariant(): ${String(onboardingTipVariant)}`)
    }
    const e2eConfig = window.api.e2e.getConfig()
    if (typeof e2eConfig.headless !== 'boolean' || typeof e2eConfig.exposeStore !== 'boolean') {
      throw new Error(`window.api.e2e.getConfig(): ${JSON.stringify(e2eConfig)}`)
    }
    const partialRejection = await window.api.ssh.listTargets().then(
      () => null,
      (error: Error) => error
    )
    if (partialRejection?.name !== 'HostMethodNotMigratedError') {
      throw new Error(
        `partially migrated namespace did not reject loudly: ${String(partialRejection)}`
      )
    }
    const rejection = await createUnmigratedNamespaceProxy<{ open: () => Promise<unknown> }>('pty')
      .open()
      .then(
        () => null,
        (error: Error) => error
      )
    if (rejection?.name !== 'HostMethodNotMigratedError') {
      throw new Error(`unmigrated namespace did not reject loudly: ${String(rejection)}`)
    }
    const keybindings = await window.api.keybindings.get()
    if (
      typeof keybindings.path !== 'string' ||
      !keybindings.overrides ||
      !Array.isArray(keybindings.diagnostics)
    ) {
      throw new Error(`window.api.keybindings.get(): ${JSON.stringify(keybindings).slice(0, 200)}`)
    }
    const keybindingsEnsured = await window.api.keybindings.ensureFile()
    if (keybindingsEnsured.exists !== true || typeof keybindingsEnsured.path !== 'string') {
      throw new Error(
        `keybindings.ensureFile(): ${JSON.stringify(keybindingsEnsured).slice(0, 200)}`
      )
    }
    const keybindingsReloaded = await window.api.keybindings.reload()
    if (keybindingsReloaded.path !== keybindings.path || keybindingsReloaded.exists !== true) {
      throw new Error(`keybindings.reload(): ${JSON.stringify(keybindingsReloaded).slice(0, 200)}`)
    }
    const keybindingAction = 'tab.newMarkdown'
    const keybindingsWritten = await window.api.keybindings.setAction({
      actionId: keybindingAction,
      bindings: ['Mod+Shift+Alt+M']
    })
    const writtenBindings =
      keybindingsWritten.platformOverrides[keybindingsWritten.platform]?.[keybindingAction]
    if (!writtenBindings || writtenBindings.length !== 1) {
      throw new Error(
        `keybindings.setAction(): ${JSON.stringify(keybindingsWritten).slice(0, 300)}`
      )
    }
    const keybindingsReset = await window.api.keybindings.setAction({
      actionId: keybindingAction,
      bindings: null
    })
    if (
      keybindingsReset.platformOverrides[keybindingsReset.platform]?.[keybindingAction] !==
      undefined
    ) {
      throw new Error(
        `keybindings.setAction(null) did not clear the platform override: ${JSON.stringify(
          keybindingsReset
        ).slice(0, 300)}`
      )
    }
    const profiles = await window.api.orcaProfiles.list()
    if (
      typeof profiles.activeProfileId !== 'string' ||
      !Array.isArray(profiles.profiles) ||
      profiles.profiles.length === 0
    ) {
      throw new Error(`window.api.orcaProfiles.list(): ${JSON.stringify(profiles).slice(0, 200)}`)
    }
    const authStatus = await window.api.orcaProfiles.authStatus()
    if (
      typeof authStatus.state !== 'string' ||
      authStatus.activeProfileId !== profiles.activeProfileId
    ) {
      throw new Error(
        `window.api.orcaProfiles.authStatus(): ${JSON.stringify(authStatus).slice(0, 200)}`
      )
    }
    const profileWriteRejection = await createMergedNamespaceProxy<{
      missing: () => Promise<unknown>
    }>('orcaProfiles', {})
      .missing()
      .then(
        () => null,
        (error: Error) => error
      )
    if (profileWriteRejection?.name !== 'HostMethodNotMigratedError') {
      throw new Error(
        `merged proxy missing() did not reject loudly: ${String(profileWriteRejection)}`
      )
    }
    const syncSettings = window.api.settings.getSync()
    if (!syncSettings || typeof syncSettings.workspaceDir !== 'string') {
      throw new Error(
        `window.api.settings.getSync(): ${JSON.stringify(syncSettings).slice(0, 200)}`
      )
    }
    const pingPayload = 'event-ping'
    const echoEvent = await new Promise<unknown>((resolve, reject) => {
      const timer = window.setTimeout(
        () => reject(new Error('hostSubscribe did not receive host:echo within 2000ms')),
        2000
      )
      const unsubscribe = hostSubscribe<string>('echo', (payload) => {
        window.clearTimeout(timer)
        unsubscribe()
        resolve(payload)
      })
      void awaitHostEventRegistration('echo')
        .then(() => invoke('host_echo', { request: { message: pingPayload } }))
        .catch((error: unknown) => {
          window.clearTimeout(timer)
          unsubscribe()
          reject(error instanceof Error ? error : new Error(String(error)))
        })
    })
    if (echoEvent !== pingPayload) {
      throw new Error(`hostSubscribe payload mismatch: ${JSON.stringify(echoEvent)}`)
    }
    // Each migrated namespace carries its own real-host assertions, so parallel namespace work
    // never edits this shared smoke page.
    const namespaceSmoke: Record<string, unknown> = {}
    for (const registration of namespaceRegistrations) {
      if (registration.smoke) {
        namespaceSmoke[String(registration.namespace)] = await registration.smoke()
      }
    }
    await report(
      'OK',
      JSON.stringify({
        url: location.href,
        platform,
        stats,
        settingsKeys: Object.keys(settings).length,
        settingsGetSyncKeys: Object.keys(syncSettings ?? {}).length,
        settingsGetSyncWorkspaceDir: syncSettings?.workspaceDir,
        workspaceDir: settings.workspaceDir,
        uiKeys: Object.keys(ui).length,
        activeView: ui.activeView,
        onboardingFlowVersion: onboarding.flowVersion,
        onboardingLastCompletedStep: onboarding.lastCompletedStep,
        onboardingOutcome: onboarding.outcome,
        onboardingKeys: Object.keys(onboarding.checklist ?? {}).length,
        keybindingsPath: keybindings.path,
        keybindingsExists: keybindings.exists,
        keybindingOverrideCount: Object.keys(keybindings.overrides).length,
        keybindingDiagnostics: keybindings.diagnostics.length,
        keybindingWriteRoundTrip: true,
        profileCount: profiles.profiles.length,
        activeProfileId: profiles.activeProfileId,
        multiProfileUi: profiles.multiProfileUi,
        authState: authStatus.state,
        authConfigured: authStatus.configured,
        authPersistence: authStatus.persistence,
        authCredentialError: authStatus.credentialError ?? null,
        echoEvent,
        namespaces: namespaceSmoke,
        partialError: partialRejection.message,
        unmigratedError: rejection.message
      })
    )
  } catch (error) {
    await report('FAIL', String(error))
  }
}

void run()
