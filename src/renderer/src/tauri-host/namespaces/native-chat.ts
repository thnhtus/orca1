import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type NativeChatApi = PreloadApi['nativeChat']
type FramePayload = {
  subscriptionId: string
  frame: Parameters<Parameters<NativeChatApi['subscribe']>[1]>[0]
}

const registration: NamespaceRegistration = {
  namespace: 'nativeChat',
  members: {
    // Tauri renders natively in the main window rather than Electron browser guests, so keep
    // visual theme snapshots no-op while preserving the PreloadApi contract.
    publishVisualGuestTheme: (
      _theme: Parameters<NonNullable<NativeChatApi['publishVisualGuestTheme']>>[0]
    ): void => {},
    readSession: (
      agent: Parameters<NativeChatApi['readSession']>[0],
      sessionId: Parameters<NativeChatApi['readSession']>[1],
      limit?: Parameters<NativeChatApi['readSession']>[2],
      transcriptPath?: Parameters<NativeChatApi['readSession']>[3],
      options?: Parameters<NativeChatApi['readSession']>[4]
    ) =>
      hostCall<Awaited<ReturnType<NativeChatApi['readSession']>>>('nativeChat.readSession', {
        agent,
        sessionId,
        limit,
        transcriptPath,
        wakeWslDistro: options?.wakeWslDistro,
        beforeOffset: options?.beforeOffset
      }),
    subscribe: (
      args: Parameters<NativeChatApi['subscribe']>[0],
      onFrame: Parameters<NativeChatApi['subscribe']>[1]
    ): (() => void) => {
      const unsubscribe = hostSubscribe<FramePayload>('nativeChat:appended', (payload) => {
        if (payload.subscriptionId === args.subscriptionId) {
          onFrame(payload.frame)
        }
      })
      void hostCall('nativeChat.subscribe', args).catch(() => {})
      return () => {
        unsubscribe()
        void hostCall('nativeChat.unsubscribe', {
          subscriptionId: args.subscriptionId
        }).catch(() => {})
      }
    },
    getConversationNameFailureOutput: (
      sessionId: Parameters<NativeChatApi['getConversationNameFailureOutput']>[0]
    ) =>
      hostCall<Awaited<ReturnType<NativeChatApi['getConversationNameFailureOutput']>>>(
        'nativeChat.getConversationNameFailureOutput',
        { sessionId }
      )
  }
}

export default registration
