import type { BrowserExtensionsBannerAssignmentReply } from '../../../../shared/browser/extensions/browser-extensions-banner'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'telemetryAssignBrowserExtensionsBanner',
  value: (): Promise<BrowserExtensionsBannerAssignmentReply> =>
    hostCall<BrowserExtensionsBannerAssignmentReply>('telemetryAssignBrowserExtensionsBanner.call'),
  smoke: async () => {
    const reply = await hostCall<BrowserExtensionsBannerAssignmentReply>(
      'telemetryAssignBrowserExtensionsBanner.call'
    )
    return { telemetryBannerStatus: reply.status }
  }
}

export default registration
