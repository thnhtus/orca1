import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import { readInjectedSettings } from '../injected'
import type { NamespaceRegistration } from '../namespace-registry'

// `settings.get`/`ui.get` return the persisted profile-state payload verbatim: the Electron
// routes serve the same rows, so the Rust host must not re-derive or default them.
const registration: NamespaceRegistration = {
  namespace: 'settings',
  members: {
    get: () => hostCall<Awaited<ReturnType<PreloadApi['settings']['get']>>>('settings.get'),
    getSync: () => readInjectedSettings(),
    onChanged: (listener: (settings: unknown) => void) =>
      hostSubscribe('settings:changed', listener)
  }
}

export default registration
