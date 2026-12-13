import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'telemetryTrack',
  value: (name: string, props: Record<string, unknown>): Promise<boolean> =>
    hostCall<boolean>('telemetryTrack.call', { name, props })
}

export default registration
