import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type ClaudeUsageApi = PreloadApi['claudeUsage']

const registration: NamespaceRegistration = {
  namespace: 'claudeUsage',
  members: {
    onConnectionChanged: (
      callback: Parameters<NonNullable<ClaudeUsageApi['onConnectionChanged']>>[0]
    ): (() => void) =>
      hostSubscribe<
        Parameters<Parameters<NonNullable<ClaudeUsageApi['onConnectionChanged']>>[0]>[0]
      >('claudeUsage:connectionChanged', callback),
    getScanState: (purpose?: Parameters<ClaudeUsageApi['getScanState']>[0]) =>
      hostCall<Awaited<ReturnType<ClaudeUsageApi['getScanState']>>>('claudeUsage.getScanState', {
        purpose
      }),
    setEnabled: (args: Parameters<ClaudeUsageApi['setEnabled']>[0]) =>
      hostCall<Awaited<ReturnType<ClaudeUsageApi['setEnabled']>>>('claudeUsage.setEnabled', args),
    refresh: (args?: Parameters<ClaudeUsageApi['refresh']>[0]) =>
      hostCall<Awaited<ReturnType<ClaudeUsageApi['refresh']>>>('claudeUsage.refresh', args ?? {}),
    getSnapshot: (
      args: Parameters<ClaudeUsageApi['getSnapshot']>[0],
      purpose?: Parameters<ClaudeUsageApi['getSnapshot']>[1]
    ) =>
      hostCall<Awaited<ReturnType<ClaudeUsageApi['getSnapshot']>>>('claudeUsage.getSnapshot', {
        ...args,
        purpose
      }),
    getSummary: (args: Parameters<ClaudeUsageApi['getSummary']>[0]) =>
      hostCall<Awaited<ReturnType<ClaudeUsageApi['getSummary']>>>('claudeUsage.getSummary', args),
    getDaily: (args: Parameters<ClaudeUsageApi['getDaily']>[0]) =>
      hostCall<Awaited<ReturnType<ClaudeUsageApi['getDaily']>>>('claudeUsage.getDaily', args),
    getBreakdown: (args: Parameters<ClaudeUsageApi['getBreakdown']>[0]) =>
      hostCall<Awaited<ReturnType<ClaudeUsageApi['getBreakdown']>>>(
        'claudeUsage.getBreakdown',
        args
      ),
    getRecentSessions: (args: Parameters<ClaudeUsageApi['getRecentSessions']>[0]) =>
      hostCall<Awaited<ReturnType<ClaudeUsageApi['getRecentSessions']>>>(
        'claudeUsage.getRecentSessions',
        args
      )
  }
}

export default registration
