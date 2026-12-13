import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type GrokAccountsApi = PreloadApi['grokAccounts']

const registration: NamespaceRegistration = {
  namespace: 'grokAccounts',
  members: {
    getStatus: (): ReturnType<GrokAccountsApi['getStatus']> =>
      hostCall<Awaited<ReturnType<GrokAccountsApi['getStatus']>>>('grokAccounts.getStatus')
  },
  smoke: async () => {
    const status =
      await hostCall<Awaited<ReturnType<GrokAccountsApi['getStatus']>>>('grokAccounts.getStatus')
    return { grokSignedInBool: typeof status.signedIn === 'boolean' }
  }
}

export default registration
