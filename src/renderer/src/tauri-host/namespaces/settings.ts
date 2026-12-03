import type { PreloadApi } from '../../../../preload/api-types'
import { applyPRBotAuthorOverride } from '../../../../shared/source-control/review-comments/pr-bot-author-overrides'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import { readInjectedSettings } from '../injected'
import type { NamespaceRegistration } from '../namespace-registry'

type GlobalSettings = Awaited<ReturnType<PreloadApi['settings']['get']>>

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
    updatePRBotAuthorOverride: (args: { author: string; isBot: boolean }) =>
      updatePRBotAuthorOverride(args),
    listFonts: () => listFonts(),
    onChanged: (listener: (settings: unknown) => void) =>
      hostSubscribe('settings:changed', listener)
  }
}

export default registration
