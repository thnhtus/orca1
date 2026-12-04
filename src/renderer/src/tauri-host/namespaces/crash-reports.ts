import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type CrashReportsApi = PreloadApi['crashReports']

const registration: NamespaceRegistration = {
  namespace: 'crashReports',
  members: {
    getLatestPending: () =>
      hostCall<Awaited<ReturnType<CrashReportsApi['getLatestPending']>>>(
        'crashReports.getLatestPending'
      ),
    getLatestReport: () =>
      hostCall<Awaited<ReturnType<CrashReportsApi['getLatestReport']>>>(
        'crashReports.getLatestReport'
      ),
    dismiss: (args: Parameters<CrashReportsApi['dismiss']>[0]) =>
      hostCall<Awaited<ReturnType<CrashReportsApi['dismiss']>>>('crashReports.dismiss', args),
    recordRendererError: (args: Parameters<CrashReportsApi['recordRendererError']>[0]) =>
      hostCall<Awaited<ReturnType<CrashReportsApi['recordRendererError']>>>(
        'crashReports.recordRendererError',
        args
      ),
    recordBreadcrumb: (args: Parameters<CrashReportsApi['recordBreadcrumb']>[0]): void => {
      void hostCall<null>('crashReports.recordBreadcrumb', args)
    },
    submit: (args: Parameters<CrashReportsApi['submit']>[0]) =>
      hostCall<Awaited<ReturnType<CrashReportsApi['submit']>>>('crashReports.submit', args),
    copyLatestDiagnostics: (args?: Parameters<CrashReportsApi['copyLatestDiagnostics']>[0]) =>
      hostCall<Awaited<ReturnType<CrashReportsApi['copyLatestDiagnostics']>>>(
        'crashReports.copyLatestDiagnostics',
        args ?? {}
      ),
    readHeapStatistics: () => null,
    readProcessMemory: async () => null
  }
}

export default registration
