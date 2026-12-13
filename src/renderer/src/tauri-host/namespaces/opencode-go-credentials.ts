import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type OpenCodeGoStatus = { apiKeyConfigured: boolean }

const registration: NamespaceRegistration = {
  namespace: 'opencodeGoCredentials',
  members: {
    getStatus: (): Promise<OpenCodeGoStatus> =>
      hostCall<OpenCodeGoStatus>('opencodeGoCredentials.getStatus'),
    saveApiKey: (key: string): Promise<OpenCodeGoStatus> =>
      hostCall<OpenCodeGoStatus>('opencodeGoCredentials.saveApiKey', { key }),
    clearApiKey: (): Promise<OpenCodeGoStatus> =>
      hostCall<OpenCodeGoStatus>('opencodeGoCredentials.clearApiKey')
  },
  smoke: async () => {
    const status = await hostCall<OpenCodeGoStatus>('opencodeGoCredentials.getStatus')
    return { opencodeGoConfiguredBool: typeof status.apiKeyConfigured === 'boolean' }
  }
}

export default registration
