import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type ComputerUsePermissionsApi = PreloadApi['computerUsePermissions']

const registration: NamespaceRegistration = {
  namespace: 'computerUsePermissions',
  members: {
    getStatus: (): ReturnType<ComputerUsePermissionsApi['getStatus']> =>
      hostCall<Awaited<ReturnType<ComputerUsePermissionsApi['getStatus']>>>(
        'computerUsePermissions.getStatus'
      ),
    openSetup: (
      args?: Parameters<ComputerUsePermissionsApi['openSetup']>[0]
    ): ReturnType<ComputerUsePermissionsApi['openSetup']> =>
      hostCall<Awaited<ReturnType<ComputerUsePermissionsApi['openSetup']>>>(
        'computerUsePermissions.openSetup',
        args ?? {}
      ),
    reset: (): ReturnType<ComputerUsePermissionsApi['reset']> =>
      hostCall<Awaited<ReturnType<ComputerUsePermissionsApi['reset']>>>(
        'computerUsePermissions.reset'
      )
  },
  smoke: async () => {
    const status = await hostCall<Awaited<ReturnType<ComputerUsePermissionsApi['getStatus']>>>(
      'computerUsePermissions.getStatus'
    )
    return { computerUsePermissionsCount: status.permissions.length }
  }
}

export default registration
