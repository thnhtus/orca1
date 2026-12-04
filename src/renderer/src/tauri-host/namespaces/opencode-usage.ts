import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type OpenCodeUsageApi = PreloadApi['openCodeUsage']

const registration: NamespaceRegistration = {
  namespace: 'openCodeUsage',
  members: {
    onConnectionChanged: (
      callback: Parameters<NonNullable<OpenCodeUsageApi['onConnectionChanged']>>[0]
    ): (() => void) =>
      hostSubscribe<
        Parameters<Parameters<NonNullable<OpenCodeUsageApi['onConnectionChanged']>>[0]>[0]
      >('openCodeUsage:connectionChanged', callback),
    getScanState: (purpose?: Parameters<OpenCodeUsageApi['getScanState']>[0]) =>
      hostCall<Awaited<ReturnType<OpenCodeUsageApi['getScanState']>>>(
        'openCodeUsage.getScanState',
        { purpose }
      ),
    setEnabled: (args: Parameters<OpenCodeUsageApi['setEnabled']>[0]) =>
      hostCall<Awaited<ReturnType<OpenCodeUsageApi['setEnabled']>>>(
        'openCodeUsage.setEnabled',
        args
      ),
    refresh: (args?: Parameters<OpenCodeUsageApi['refresh']>[0]) =>
      hostCall<Awaited<ReturnType<OpenCodeUsageApi['refresh']>>>(
        'openCodeUsage.refresh',
        args ?? {}
      ),
    getSnapshot: (
      args: Parameters<OpenCodeUsageApi['getSnapshot']>[0],
      purpose?: Parameters<OpenCodeUsageApi['getSnapshot']>[1]
    ) =>
      hostCall<Awaited<ReturnType<OpenCodeUsageApi['getSnapshot']>>>('openCodeUsage.getSnapshot', {
        ...args,
        purpose
      }),
    getSummary: (args: Parameters<OpenCodeUsageApi['getSummary']>[0]) =>
      hostCall<Awaited<ReturnType<OpenCodeUsageApi['getSummary']>>>(
        'openCodeUsage.getSummary',
        args
      ),
    getDaily: (args: Parameters<OpenCodeUsageApi['getDaily']>[0]) =>
      hostCall<Awaited<ReturnType<OpenCodeUsageApi['getDaily']>>>('openCodeUsage.getDaily', args),
    getBreakdown: (args: Parameters<OpenCodeUsageApi['getBreakdown']>[0]) =>
      hostCall<Awaited<ReturnType<OpenCodeUsageApi['getBreakdown']>>>(
        'openCodeUsage.getBreakdown',
        args
      ),
    getRecentSessions: (args: Parameters<OpenCodeUsageApi['getRecentSessions']>[0]) =>
      hostCall<Awaited<ReturnType<OpenCodeUsageApi['getRecentSessions']>>>(
        'openCodeUsage.getRecentSessions',
        args
      )
  }
}

export default registration
