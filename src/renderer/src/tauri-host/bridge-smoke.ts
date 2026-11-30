import { createUnmigratedNamespaceProxy, requireTauriInvoke } from './host-call'
import { hostSubscribe, awaitHostEventRegistration } from './host-events'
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
    const onboardingWriteRejection = await window.api.onboarding.update({}).then(
      () => null,
      (error: Error) => error
    )
    if (onboardingWriteRejection?.name !== 'HostMethodNotMigratedError') {
      throw new Error(
        `onboarding.update did not reject loudly: ${String(onboardingWriteRejection)}`
      )
    }
    const partialRejection = await window.api.settings.set({}).then(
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
    const keybindingWriteRejection = await window.api.keybindings.reload().then(
      () => null,
      (error: Error) => error
    )
    if (keybindingWriteRejection?.name !== 'HostMethodNotMigratedError') {
      throw new Error(
        `keybindings.reload did not reject loudly: ${String(keybindingWriteRejection)}`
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
    const profileWriteRejection = await window.api.orcaProfiles.createLocal({}).then(
      () => null,
      (error: Error) => error
    )
    if (profileWriteRejection?.name !== 'HostMethodNotMigratedError') {
      throw new Error(
        `orcaProfiles.createLocal did not reject loudly: ${String(profileWriteRejection)}`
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
        profileCount: profiles.profiles.length,
        activeProfileId: profiles.activeProfileId,
        multiProfileUi: profiles.multiProfileUi,
        authState: authStatus.state,
        authConfigured: authStatus.configured,
        authPersistence: authStatus.persistence,
        authCredentialError: authStatus.credentialError ?? null,
        echoEvent,
        partialError: partialRejection.message,
        unmigratedError: rejection.message
      })
    )
  } catch (error) {
    await report('FAIL', String(error))
  }
}

void run()
