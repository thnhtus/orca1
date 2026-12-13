import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type MacosTccPromptsApi = PreloadApi['macosTccPrompts']

const registration: NamespaceRegistration = {
  namespace: 'macosTccPrompts',
  members: {
    onThreshold: (callback: Parameters<MacosTccPromptsApi['onThreshold']>[0]) =>
      hostSubscribe('macosTccPrompts:threshold', callback),
    consumePending: (): ReturnType<MacosTccPromptsApi['consumePending']> =>
      hostCall<Awaited<ReturnType<MacosTccPromptsApi['consumePending']>>>(
        'macosTccPrompts.consumePending'
      ),
    acknowledgePending: (claimId: number): Promise<void> =>
      hostCall<void>('macosTccPrompts.acknowledgePending', { claimId }),
    releasePending: (claimId: number): Promise<void> =>
      hostCall<void>('macosTccPrompts.releasePending', { claimId }),
    dismiss: (): Promise<void> => hostCall<void>('macosTccPrompts.dismiss')
  },
  smoke: async () => ({
    macosTccPendingNull:
      (await hostCall<Awaited<ReturnType<MacosTccPromptsApi['consumePending']>>>(
        'macosTccPrompts.consumePending'
      )) === null
  })
}

export default registration
