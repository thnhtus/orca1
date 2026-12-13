import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'stats',
  members: {
    getSummary: () =>
      hostCall<Awaited<ReturnType<PreloadApi['stats']['getSummary']>>>('stats.getSummary')
  }
}

export default registration
