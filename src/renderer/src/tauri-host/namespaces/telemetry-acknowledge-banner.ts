import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'telemetryAcknowledgeBanner',
  value: (): Promise<void> => hostCall<void>('telemetryAcknowledgeBanner.call')
}

export default registration
