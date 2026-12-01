import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'ui',
  members: {
    get: () => hostCall<Awaited<ReturnType<PreloadApi['ui']['get']>>>('ui.get'),
    onStateChanged: (listener: (state: unknown) => void) =>
      hostSubscribe('ui:stateChanged', listener)
  }
}

export default registration
