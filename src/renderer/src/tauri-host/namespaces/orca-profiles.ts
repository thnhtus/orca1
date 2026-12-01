import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'orcaProfiles',
  members: {
    list: () =>
      hostCall<Awaited<ReturnType<PreloadApi['orcaProfiles']['list']>>>('orcaProfiles.list'),
    authStatus: () =>
      hostCall<Awaited<ReturnType<PreloadApi['orcaProfiles']['authStatus']>>>(
        'orcaProfiles.authStatus'
      )
  }
}

export default registration
