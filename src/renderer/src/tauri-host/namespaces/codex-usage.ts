import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type CodexUsageApi = PreloadApi['codexUsage']

const registration: NamespaceRegistration = {
  namespace: 'codexUsage',
  members: {
    onConnectionChanged: (
      callback: Parameters<NonNullable<CodexUsageApi['onConnectionChanged']>>[0]
    ): (() => void) =>
      hostSubscribe<
        Parameters<Parameters<NonNullable<CodexUsageApi['onConnectionChanged']>>[0]>[0]
      >('codexUsage:connectionChanged', callback),
    getScanState: (purpose?: Parameters<CodexUsageApi['getScanState']>[0]) =>
      hostCall<Awaited<ReturnType<CodexUsageApi['getScanState']>>>('codexUsage.getScanState', {
        purpose
      }),
    setEnabled: (args: Parameters<CodexUsageApi['setEnabled']>[0]) =>
      hostCall<Awaited<ReturnType<CodexUsageApi['setEnabled']>>>('codexUsage.setEnabled', args),
    refresh: (args?: Parameters<CodexUsageApi['refresh']>[0]) =>
      hostCall<Awaited<ReturnType<CodexUsageApi['refresh']>>>('codexUsage.refresh', args ?? {}),
    getSnapshot: (
      args: Parameters<CodexUsageApi['getSnapshot']>[0],
      purpose?: Parameters<CodexUsageApi['getSnapshot']>[1]
    ) =>
      hostCall<Awaited<ReturnType<CodexUsageApi['getSnapshot']>>>('codexUsage.getSnapshot', {
        ...args,
        purpose
      }),
    getSummary: (args: Parameters<CodexUsageApi['getSummary']>[0]) =>
      hostCall<Awaited<ReturnType<CodexUsageApi['getSummary']>>>('codexUsage.getSummary', args),
    getDaily: (args: Parameters<CodexUsageApi['getDaily']>[0]) =>
      hostCall<Awaited<ReturnType<CodexUsageApi['getDaily']>>>('codexUsage.getDaily', args),
    getBreakdown: (args: Parameters<CodexUsageApi['getBreakdown']>[0]) =>
      hostCall<Awaited<ReturnType<CodexUsageApi['getBreakdown']>>>('codexUsage.getBreakdown', args),
    getRecentSessions: (args: Parameters<CodexUsageApi['getRecentSessions']>[0]) =>
      hostCall<Awaited<ReturnType<CodexUsageApi['getRecentSessions']>>>(
        'codexUsage.getRecentSessions',
        args
      )
  }
}

export default registration
