import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type DashboardApi = PreloadApi['dashboard']

const registration: NamespaceRegistration = {
  namespace: 'dashboard',
  members: {
    openPopout: async (): Promise<void> => {
      await hostCall<null>('dashboard.openPopout')
    },
    publishSnapshot: async (
      snapshot: Parameters<DashboardApi['publishSnapshot']>[0]
    ): Promise<void> => {
      await hostCall<null>('dashboard.publishSnapshot', snapshot)
    },
    getPopoutOpen: () => hostCall<boolean>('dashboard.getPopoutOpen'),
    onPopoutOpenChanged: (
      callback: Parameters<DashboardApi['onPopoutOpenChanged']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<DashboardApi['onPopoutOpenChanged']>[0]>[0]>(
        'dashboard:popoutOpenChanged',
        callback
      ),
    onSnapshotRequested: (
      callback: Parameters<DashboardApi['onSnapshotRequested']>[0]
    ): (() => void) =>
      hostSubscribe<unknown>('dashboard:snapshotRequested', () => {
        callback()
      }),
    onRevealAgent: (callback: Parameters<DashboardApi['onRevealAgent']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<DashboardApi['onRevealAgent']>[0]>[0]>(
        'dashboard:revealAgent',
        callback
      ),
    onAckAgent: (callback: Parameters<DashboardApi['onAckAgent']>[0]): (() => void) =>
      hostSubscribe<{ paneKey: string; intent: 'view' | 'explicit' }>(
        'dashboard:ackAgent',
        (payload) => {
          callback(payload.paneKey, payload.intent)
        }
      ),
    requestSnapshot: async (): Promise<void> => {
      await hostCall<null>('dashboard.requestSnapshot')
    },
    onSnapshot: (callback: Parameters<DashboardApi['onSnapshot']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<DashboardApi['onSnapshot']>[0]>[0]>(
        'dashboard:snapshot',
        callback
      ),
    revealAgent: async (args: Parameters<DashboardApi['revealAgent']>[0]): Promise<void> => {
      await hostCall<null>('dashboard.revealAgent', args)
    },
    ackAgent: async (
      paneKey: Parameters<DashboardApi['ackAgent']>[0],
      intent: Parameters<DashboardApi['ackAgent']>[1]
    ): Promise<void> => {
      await hostCall<null>('dashboard.ackAgent', { paneKey, intent })
    }
  }
}

export default registration
