import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type MuseUsageApi = PreloadApi['museUsage']

const registration: NamespaceRegistration = {
  namespace: 'museUsage',
  members: {
    onConnectionChanged: (
      callback: Parameters<NonNullable<MuseUsageApi['onConnectionChanged']>>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<NonNullable<MuseUsageApi['onConnectionChanged']>>[0]>[0]>(
        'museUsage:connectionChanged',
        callback
      ),
    getScanState: (purpose?: Parameters<MuseUsageApi['getScanState']>[0]) =>
      hostCall<Awaited<ReturnType<MuseUsageApi['getScanState']>>>('museUsage.getScanState', {
        purpose
      }),
    setEnabled: (args: Parameters<MuseUsageApi['setEnabled']>[0]) =>
      hostCall<Awaited<ReturnType<MuseUsageApi['setEnabled']>>>('museUsage.setEnabled', args),
    refresh: (args?: Parameters<MuseUsageApi['refresh']>[0]) =>
      hostCall<Awaited<ReturnType<MuseUsageApi['refresh']>>>('museUsage.refresh', args ?? {}),
    getSnapshot: (
      args: Parameters<MuseUsageApi['getSnapshot']>[0],
      purpose?: Parameters<MuseUsageApi['getSnapshot']>[1]
    ) =>
      hostCall<Awaited<ReturnType<MuseUsageApi['getSnapshot']>>>('museUsage.getSnapshot', {
        ...args,
        purpose
      }),
    getSummary: (args: Parameters<MuseUsageApi['getSummary']>[0]) =>
      hostCall<Awaited<ReturnType<MuseUsageApi['getSummary']>>>('museUsage.getSummary', args),
    getDaily: (args: Parameters<MuseUsageApi['getDaily']>[0]) =>
      hostCall<Awaited<ReturnType<MuseUsageApi['getDaily']>>>('museUsage.getDaily', args),
    getBreakdown: (args: Parameters<MuseUsageApi['getBreakdown']>[0]) =>
      hostCall<Awaited<ReturnType<MuseUsageApi['getBreakdown']>>>('museUsage.getBreakdown', args),
    getRecentSessions: (args: Parameters<MuseUsageApi['getRecentSessions']>[0]) =>
      hostCall<Awaited<ReturnType<MuseUsageApi['getRecentSessions']>>>(
        'museUsage.getRecentSessions',
        args
      )
  }
}

export default registration
