import type { TelemetryConsentState } from '../../../../shared/telemetry/telemetry-consent-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'telemetryGetConsentState',
  value: (): Promise<TelemetryConsentState> =>
    hostCall<TelemetryConsentState>('telemetryGetConsentState.call'),
  smoke: async () => {
    const consent = await hostCall<TelemetryConsentState>('telemetryGetConsentState.call')
    return { telemetryConsentEffective: consent.effective }
  }
}

export default registration
