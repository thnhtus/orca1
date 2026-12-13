import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type RateLimitsApi = PreloadApi['rateLimits']

const registration: NamespaceRegistration = {
  namespace: 'rateLimits',
  members: {
    get: () => hostCall<Awaited<ReturnType<RateLimitsApi['get']>>>('rateLimits.get'),
    refresh: () => hostCall<Awaited<ReturnType<RateLimitsApi['refresh']>>>('rateLimits.refresh'),
    refreshOnOwnerReturn: async (): Promise<void> => {
      await hostCall<null>('rateLimits.refreshOnOwnerReturn')
    },
    refreshCodexForTarget: (target: Parameters<RateLimitsApi['refreshCodexForTarget']>[0]) =>
      hostCall<Awaited<ReturnType<RateLimitsApi['refreshCodexForTarget']>>>(
        'rateLimits.refreshCodexForTarget',
        target
      ),
    consumeCodexResetCredit: () =>
      hostCall<Awaited<ReturnType<RateLimitsApi['consumeCodexResetCredit']>>>(
        'rateLimits.consumeCodexResetCredit'
      ),
    refreshClaudeForTarget: (target: Parameters<RateLimitsApi['refreshClaudeForTarget']>[0]) =>
      hostCall<Awaited<ReturnType<RateLimitsApi['refreshClaudeForTarget']>>>(
        'rateLimits.refreshClaudeForTarget',
        target
      ),
    fetchInactiveClaudeAccounts: async (): Promise<void> => {
      await hostCall<null>('rateLimits.fetchInactiveClaudeAccounts')
    },
    fetchInactiveCodexAccounts: async (): Promise<void> => {
      await hostCall<null>('rateLimits.fetchInactiveCodexAccounts')
    },
    refreshGrok: () =>
      hostCall<Awaited<ReturnType<RateLimitsApi['refreshGrok']>>>('rateLimits.refreshGrok'),
    readUsageForRuntimeTarget: (
      target: Parameters<RateLimitsApi['readUsageForRuntimeTarget']>[0],
      providers: Parameters<RateLimitsApi['readUsageForRuntimeTarget']>[1]
    ) =>
      hostCall<Awaited<ReturnType<RateLimitsApi['readUsageForRuntimeTarget']>>>(
        'rateLimits.readUsageForRuntimeTarget',
        { target, providers }
      ),
    onUpdate: (callback: Parameters<RateLimitsApi['onUpdate']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<RateLimitsApi['onUpdate']>[0]>[0]>(
        'rateLimits:update',
        callback
      )
  }
}

export default registration
