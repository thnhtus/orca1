import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type DeveloperPermissionsApi = PreloadApi['developerPermissions']

const registration: NamespaceRegistration = {
  namespace: 'developerPermissions',
  members: {
    getStatus: (): ReturnType<DeveloperPermissionsApi['getStatus']> =>
      hostCall<Awaited<ReturnType<DeveloperPermissionsApi['getStatus']>>>(
        'developerPermissions.getStatus'
      ),
    request: (
      args: Parameters<DeveloperPermissionsApi['request']>[0]
    ): ReturnType<DeveloperPermissionsApi['request']> =>
      hostCall<Awaited<ReturnType<DeveloperPermissionsApi['request']>>>(
        'developerPermissions.request',
        args
      ),
    openSettings: (args: Parameters<DeveloperPermissionsApi['openSettings']>[0]): Promise<void> =>
      hostCall<void>('developerPermissions.openSettings', args),
    testLocalNetworkConnection: (
      args: Parameters<DeveloperPermissionsApi['testLocalNetworkConnection']>[0]
    ): ReturnType<DeveloperPermissionsApi['testLocalNetworkConnection']> =>
      hostCall<Awaited<ReturnType<DeveloperPermissionsApi['testLocalNetworkConnection']>>>(
        'developerPermissions.testLocalNetworkConnection',
        args
      )
  },
  smoke: async () => {
    const list = await hostCall<Awaited<ReturnType<DeveloperPermissionsApi['getStatus']>>>(
      'developerPermissions.getStatus'
    )
    return { developerPermissionCount: list.length }
  }
}

export default registration
