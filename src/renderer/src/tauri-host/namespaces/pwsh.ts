import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'pwsh',
  members: {
    isAvailable: (): Promise<boolean> => hostCall<boolean>('pwsh.isAvailable')
  },
  smoke: async () => ({
    pwshAvailable: await hostCall<boolean>('pwsh.isAvailable')
  })
}

export default registration
