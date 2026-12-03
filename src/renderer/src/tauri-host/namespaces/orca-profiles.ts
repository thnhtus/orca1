import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type ProfilesApi = PreloadApi['orcaProfiles']

const registration: NamespaceRegistration = {
  namespace: 'orcaProfiles',
  members: {
    list: () => hostCall<Awaited<ReturnType<ProfilesApi['list']>>>('orcaProfiles.list'),
    authStatus: () =>
      hostCall<Awaited<ReturnType<ProfilesApi['authStatus']>>>('orcaProfiles.authStatus'),
    createLocal: (args?: Parameters<ProfilesApi['createLocal']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['createLocal']>>>(
        'orcaProfiles.createLocal',
        args ?? {}
      ),
    switchProfile: (args: Parameters<ProfilesApi['switchProfile']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['switchProfile']>>>(
        'orcaProfiles.switchProfile',
        args
      )
  }
}

export default registration
