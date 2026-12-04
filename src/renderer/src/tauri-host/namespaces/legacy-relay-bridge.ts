import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type LegacyRelayBridgeApi = NonNullable<PreloadApi['legacyRelayBridge']>

const registration: NamespaceRegistration = {
  namespace: 'legacyRelayBridge',
  members: {
    listPanes: () =>
      hostCall<Awaited<ReturnType<LegacyRelayBridgeApi['listPanes']>>>(
        'legacyRelayBridge.listPanes'
      ),
    attach: (args: Parameters<LegacyRelayBridgeApi['attach']>[0]) =>
      hostCall<Awaited<ReturnType<LegacyRelayBridgeApi['attach']>>>(
        'legacyRelayBridge.attach',
        args
      ),
    write: (args: Parameters<LegacyRelayBridgeApi['write']>[0]): void => {
      void hostCall<void>('legacyRelayBridge.write', args).catch(() => {})
    },
    resize: (args: Parameters<LegacyRelayBridgeApi['resize']>[0]): void => {
      void hostCall<void>('legacyRelayBridge.resize', args).catch(() => {})
    },
    detach: (args: Parameters<LegacyRelayBridgeApi['detach']>[0]): void => {
      void hostCall<void>('legacyRelayBridge.detach', args).catch(() => {})
    },
    close: (args: Parameters<LegacyRelayBridgeApi['close']>[0]) =>
      hostCall<Awaited<ReturnType<LegacyRelayBridgeApi['close']>>>('legacyRelayBridge.close', args),
    setOutputPaused: (args: Parameters<LegacyRelayBridgeApi['setOutputPaused']>[0]): void => {
      void hostCall<void>('legacyRelayBridge.setOutputPaused', args).catch(() => {})
    },
    onPanes: (callback: Parameters<LegacyRelayBridgeApi['onPanes']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<LegacyRelayBridgeApi['onPanes']>[0]>[0]>(
        'legacyRelayBridge:panes',
        callback
      ),
    onData: (callback: Parameters<LegacyRelayBridgeApi['onData']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<LegacyRelayBridgeApi['onData']>[0]>[0]>(
        'legacyRelayBridge:data',
        callback
      ),
    onReplay: (callback: Parameters<LegacyRelayBridgeApi['onReplay']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<LegacyRelayBridgeApi['onReplay']>[0]>[0]>(
        'legacyRelayBridge:replay',
        callback
      ),
    onExit: (callback: Parameters<LegacyRelayBridgeApi['onExit']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<LegacyRelayBridgeApi['onExit']>[0]>[0]>(
        'legacyRelayBridge:exit',
        callback
      )
  }
}

export default registration
