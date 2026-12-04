import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type MiniMaxCredentialsStatus = Awaited<ReturnType<PreloadApi['minimaxCredentials']['getStatus']>>

const registration: NamespaceRegistration = {
  namespace: 'minimaxCredentials',
  members: {
    getStatus: (): Promise<MiniMaxCredentialsStatus> =>
      hostCall<MiniMaxCredentialsStatus>('minimaxCredentials.getStatus'),
    saveCookie: (cookie: string): Promise<MiniMaxCredentialsStatus> =>
      hostCall<MiniMaxCredentialsStatus>('minimaxCredentials.saveCookie', { cookie }),
    clearCookie: (): Promise<MiniMaxCredentialsStatus> =>
      hostCall<MiniMaxCredentialsStatus>('minimaxCredentials.clearCookie'),
    saveApiKey: (key: string): Promise<MiniMaxCredentialsStatus> =>
      hostCall<MiniMaxCredentialsStatus>('minimaxCredentials.saveApiKey', { key }),
    clearApiKey: (): Promise<MiniMaxCredentialsStatus> =>
      hostCall<MiniMaxCredentialsStatus>('minimaxCredentials.clearApiKey')
  },
  smoke: async () => {
    const status = await hostCall<MiniMaxCredentialsStatus>('minimaxCredentials.getStatus')
    return { minimaxConfiguredBool: typeof status.configured === 'boolean' }
  }
}

export default registration
