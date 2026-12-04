import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type CodexConfigSyncApi = PreloadApi['codexConfigSync']

const registration: NamespaceRegistration = {
  namespace: 'codexConfigSync',
  members: {
    status: (): ReturnType<CodexConfigSyncApi['status']> =>
      hostCall<Awaited<ReturnType<CodexConfigSyncApi['status']>>>('codexConfigSync.status')
  },
  smoke: async () => {
    const status =
      await hostCall<Awaited<ReturnType<CodexConfigSyncApi['status']>>>('codexConfigSync.status')
    return { codexConfigSyncState: status.state }
  }
}

export default registration
