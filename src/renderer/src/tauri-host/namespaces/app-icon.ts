import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'appIcon',
  members: {
    removeCustom: async (): Promise<void> => {
      await hostCall<null>('appIcon.removeCustom')
    }
  }
}

export default registration
