import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type LocalhostWorktreeLabelsApi = PreloadApi['localhostWorktreeLabels']

const registration: NamespaceRegistration = {
  namespace: 'localhostWorktreeLabels',
  members: {
    register: (
      args: Parameters<LocalhostWorktreeLabelsApi['register']>[0]
    ): ReturnType<LocalhostWorktreeLabelsApi['register']> =>
      hostCall<Awaited<ReturnType<LocalhostWorktreeLabelsApi['register']>>>(
        'localhostWorktreeLabels.register',
        args
      )
  }
}

export default registration
