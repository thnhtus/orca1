import { createUnmigratedNamespaceProxy, requireTauriInvoke } from './host-call'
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
    await report(
      'OK',
      JSON.stringify({
        url: location.href,
        platform,
        stats,
        settingsKeys: Object.keys(settings).length,
        workspaceDir: settings.workspaceDir,
        uiKeys: Object.keys(ui).length,
        activeView: ui.activeView,
        partialError: partialRejection.message,
        unmigratedError: rejection.message
      })
    )
  } catch (error) {
    await report('FAIL', String(error))
  }
}

void run()
