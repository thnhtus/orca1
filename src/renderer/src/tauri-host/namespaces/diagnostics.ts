import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type DiagnosticsApi = PreloadApi['diagnostics']

const registration: NamespaceRegistration = {
  namespace: 'diagnostics',
  members: {
    getStatus: () =>
      hostCall<Awaited<ReturnType<DiagnosticsApi['getStatus']>>>('diagnostics.getStatus'),
    collectBundle: (lookbackMinutes?: Parameters<DiagnosticsApi['collectBundle']>[0]) =>
      hostCall<Awaited<ReturnType<DiagnosticsApi['collectBundle']>>>('diagnostics.collectBundle', {
        lookbackMinutes
      }),
    openBundlePreview: async (
      bundleSubmissionId: Parameters<DiagnosticsApi['openBundlePreview']>[0]
    ): Promise<void> => {
      await hostCall<null>('diagnostics.openBundlePreview', { bundleSubmissionId })
    },
    discardBundlePreview: async (
      bundleSubmissionId: Parameters<DiagnosticsApi['discardBundlePreview']>[0]
    ): Promise<void> => {
      await hostCall<null>('diagnostics.discardBundlePreview', { bundleSubmissionId })
    },
    uploadBundle: (bundleSubmissionId: Parameters<DiagnosticsApi['uploadBundle']>[0]) =>
      hostCall<Awaited<ReturnType<DiagnosticsApi['uploadBundle']>>>('diagnostics.uploadBundle', {
        bundleSubmissionId
      }),
    deleteBundle: async (
      ticketId: Parameters<DiagnosticsApi['deleteBundle']>[0]
    ): Promise<void> => {
      await hostCall<null>('diagnostics.deleteBundle', { ticketId })
    }
  }
}

export default registration
