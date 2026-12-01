import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'onboarding',
  members: {
    get: () => hostCall<Awaited<ReturnType<PreloadApi['onboarding']['get']>>>('onboarding.get')
  }
}

export default registration
