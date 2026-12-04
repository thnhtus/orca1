import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type NotificationsApi = PreloadApi['notifications']

const registration: NamespaceRegistration = {
  namespace: 'notifications',
  members: {
    getDesktopAwayState: () =>
      hostCall<Awaited<ReturnType<NotificationsApi['getDesktopAwayState']>>>(
        'notifications.getDesktopAwayState'
      ),
    dispatch: (args: Parameters<NotificationsApi['dispatch']>[0]) =>
      hostCall<Awaited<ReturnType<NotificationsApi['dispatch']>>>('notifications.dispatch', args),
    acknowledgeAttention: (
      acknowledgement: Parameters<NotificationsApi['acknowledgeAttention']>[0],
      executionHost?: Parameters<NotificationsApi['acknowledgeAttention']>[1]
    ) =>
      hostCall<Awaited<ReturnType<NotificationsApi['acknowledgeAttention']>>>(
        'notifications.acknowledgeAttention',
        { acknowledgement, executionHost }
      ),
    dismiss: (
      ids: Parameters<NotificationsApi['dismiss']>[0],
      paneKeys?: Parameters<NotificationsApi['dismiss']>[1],
      reads?: Parameters<NotificationsApi['dismiss']>[2]
    ) =>
      hostCall<Awaited<ReturnType<NotificationsApi['dismiss']>>>('notifications.dismiss', {
        ids,
        paneKeys,
        reads
      }),
    settleStructuredPrompts: async (
      scope: Parameters<NotificationsApi['settleStructuredPrompts']>[0],
      sessionId: Parameters<NotificationsApi['settleStructuredPrompts']>[1],
      executionHost?: Parameters<NotificationsApi['settleStructuredPrompts']>[2]
    ): Promise<void> => {
      await hostCall<null>('notifications.settleStructuredPrompts', {
        scope,
        sessionId,
        executionHost
      })
    },
    openSystemSettings: async (): Promise<void> => {
      await hostCall<null>('notifications.openSystemSettings')
    },
    getPermissionStatus: () =>
      hostCall<Awaited<ReturnType<NotificationsApi['getPermissionStatus']>>>(
        'notifications.getPermissionStatus'
      ),
    probeDelivery: (args?: Parameters<NotificationsApi['probeDelivery']>[0]) =>
      hostCall<Awaited<ReturnType<NotificationsApi['probeDelivery']>>>(
        'notifications.probeDelivery',
        args ?? {}
      ),
    playSound: (options?: Parameters<NotificationsApi['playSound']>[0]) =>
      hostCall<Awaited<ReturnType<NotificationsApi['playSound']>>>(
        'notifications.playSound',
        options ?? {}
      )
  }
}

export default registration
