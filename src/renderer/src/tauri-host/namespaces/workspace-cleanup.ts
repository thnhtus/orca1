import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type WorkspaceCleanupApi = PreloadApi['workspaceCleanup']
type ScanProgress = Parameters<NonNullable<Parameters<WorkspaceCleanupApi['scan']>[1]>>[0]

function nextScanId(): string {
  const bytes = new Uint8Array(16)
  crypto.getRandomValues(bytes)
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('')
}

const registration: NamespaceRegistration = {
  namespace: 'workspaceCleanup',
  members: {
    scan: (
      args?: Parameters<WorkspaceCleanupApi['scan']>[0],
      onProgress?: Parameters<WorkspaceCleanupApi['scan']>[1]
    ) => {
      if (!onProgress) {
        return hostCall<Awaited<ReturnType<WorkspaceCleanupApi['scan']>>>(
          'workspaceCleanup.scan',
          args ?? {}
        )
      }
      const scanId = args?.scanId ?? nextScanId()
      const unsubscribe = hostSubscribe<ScanProgress>(
        'workspaceCleanup:scanProgress',
        (progress) => {
          if (progress.scanId === scanId) {
            onProgress(progress)
          }
        }
      )
      return hostCall<Awaited<ReturnType<WorkspaceCleanupApi['scan']>>>('workspaceCleanup.scan', {
        ...args,
        scanId
      }).finally(() => unsubscribe())
    },
    cancelScan: (scanId: string) => hostCall<boolean>('workspaceCleanup.cancelScan', { scanId }),
    getCachedScan: () =>
      hostCall<Awaited<ReturnType<WorkspaceCleanupApi['getCachedScan']>>>(
        'workspaceCleanup.getCachedScan'
      ),
    dismiss: async (args: Parameters<WorkspaceCleanupApi['dismiss']>[0]): Promise<void> => {
      await hostCall<null>('workspaceCleanup.dismiss', args)
    },
    clearDismissals: async (): Promise<void> => {
      await hostCall<null>('workspaceCleanup.clearDismissals')
    },
    beginRemovalSnapshotPruneBatch: async (
      args: Parameters<NonNullable<WorkspaceCleanupApi['beginRemovalSnapshotPruneBatch']>>[0]
    ): Promise<void> => {
      await hostCall<null>('workspaceCleanup.beginRemovalSnapshotPruneBatch', args)
    },
    recordRemovalSnapshotPrune: async (
      args: Parameters<NonNullable<WorkspaceCleanupApi['recordRemovalSnapshotPrune']>>[0]
    ): Promise<void> => {
      await hostCall<null>('workspaceCleanup.recordRemovalSnapshotPrune', args)
    },
    finishRemovalSnapshotPruneBatch: async (
      args: Parameters<NonNullable<WorkspaceCleanupApi['finishRemovalSnapshotPruneBatch']>>[0]
    ): Promise<void> => {
      await hostCall<null>('workspaceCleanup.finishRemovalSnapshotPruneBatch', args)
    },
    onRunFinished: (callback: Parameters<WorkspaceCleanupApi['onRunFinished']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<WorkspaceCleanupApi['onRunFinished']>[0]>[0]>(
        'workspaceCleanup:runFinished',
        callback
      )
  }
}

export default registration
