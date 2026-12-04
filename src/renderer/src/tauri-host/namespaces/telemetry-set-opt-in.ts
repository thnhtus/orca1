import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'telemetrySetOptIn',
  value: (optedIn: boolean): Promise<void> => hostCall<void>('telemetrySetOptIn.call', { optedIn })
}

export default registration
