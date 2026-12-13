import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type CursorAccountsApi = PreloadApi['cursorAccounts']

const registration: NamespaceRegistration = {
  namespace: 'cursorAccounts',
  members: {
    getStatus: (): ReturnType<CursorAccountsApi['getStatus']> =>
      hostCall<Awaited<ReturnType<CursorAccountsApi['getStatus']>>>('cursorAccounts.getStatus')
  },
  smoke: async () => {
    const status = await hostCall<Awaited<ReturnType<CursorAccountsApi['getStatus']>>>(
      'cursorAccounts.getStatus'
    )
    return { cursorSignedInBool: typeof status.signedIn === 'boolean' }
  }
}

export default registration
