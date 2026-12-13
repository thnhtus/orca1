import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'gitBash',
  members: {
    isAvailable: (): Promise<boolean> => hostCall<boolean>('gitBash.isAvailable')
  },
  smoke: async () => ({
    gitBashAvailable: await hostCall<boolean>('gitBash.isAvailable')
  })
}

export default registration
