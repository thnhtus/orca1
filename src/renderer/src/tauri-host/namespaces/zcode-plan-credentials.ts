import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type ZcodePlanCredentialsStatus = Awaited<
  ReturnType<PreloadApi['zcodePlanCredentials']['getStatus']>
>

const registration: NamespaceRegistration = {
  namespace: 'zcodePlanCredentials',
  members: {
    getStatus: (): Promise<ZcodePlanCredentialsStatus> =>
      hostCall<ZcodePlanCredentialsStatus>('zcodePlanCredentials.getStatus'),
    saveApiKey: (key: string): Promise<ZcodePlanCredentialsStatus> =>
      hostCall<ZcodePlanCredentialsStatus>('zcodePlanCredentials.saveApiKey', { key }),
    clearApiKey: (): Promise<ZcodePlanCredentialsStatus> =>
      hostCall<ZcodePlanCredentialsStatus>('zcodePlanCredentials.clearApiKey')
  },
  smoke: async () => {
    const status = await hostCall<ZcodePlanCredentialsStatus>('zcodePlanCredentials.getStatus')
    return {
      zcodeApiKeyConfiguredBool: typeof status.apiKeyConfigured === 'boolean',
      zcodeCliConfiguredBool: typeof status.zcodeCliConfigured === 'boolean'
    }
  }
}

export default registration
