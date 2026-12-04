import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type MemoryApi = PreloadApi['memory']

const registration: NamespaceRegistration = {
  namespace: 'memory',
  members: {
    getSnapshot: (
      admission?: Parameters<MemoryApi['getSnapshot']>[0]
    ): ReturnType<MemoryApi['getSnapshot']> =>
      hostCall<Awaited<ReturnType<MemoryApi['getSnapshot']>>>('memory.getSnapshot', { admission }),
    readPerfNoticeSignals: (): ReturnType<MemoryApi['readPerfNoticeSignals']> =>
      hostCall<Awaited<ReturnType<MemoryApi['readPerfNoticeSignals']>>>(
        'memory.readPerfNoticeSignals'
      ),
    countHiddenBrowserPages: (hiddenForMs: number): Promise<number> =>
      hostCall<number>('memory.countHiddenBrowserPages', { hiddenForMs }),
    resourceWindowVisible: (): Promise<boolean> =>
      hostCall<boolean>('memory.resourceWindowVisible'),
    onResourceWindowVisibility: (
      callback: Parameters<MemoryApi['onResourceWindowVisibility']>[0]
    ) => hostSubscribe('memory:resourceWindowVisibility', callback)
  },
  smoke: async () => {
    const snap = await hostCall<Awaited<ReturnType<MemoryApi['getSnapshot']>>>('memory.getSnapshot')
    return {
      memoryTotalBytesType: typeof snap.totalMemory,
      memoryCores: snap.host.cpuCoreCount
    }
  }
}

export default registration
