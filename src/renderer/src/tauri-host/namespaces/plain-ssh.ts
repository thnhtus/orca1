import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type PlainSshApi = NonNullable<PreloadApi['plainSsh']>

const registration: NamespaceRegistration = {
  namespace: 'plainSsh',
  members: {
    open: (args: Parameters<PlainSshApi['open']>[0]) =>
      hostCall<Awaited<ReturnType<PlainSshApi['open']>>>('plainSsh.open', args),
    write: (args: Parameters<PlainSshApi['write']>[0]): void => {
      void hostCall<void>('plainSsh.write', args).catch(() => {})
    },
    resize: (args: Parameters<PlainSshApi['resize']>[0]): void => {
      void hostCall<void>('plainSsh.resize', args).catch(() => {})
    },
    close: (args: Parameters<PlainSshApi['close']>[0]): void => {
      void hostCall<void>('plainSsh.close', args).catch(() => {})
    },
    ack: (args: Parameters<PlainSshApi['ack']>[0]): void => {
      void hostCall<void>('plainSsh.ack', args).catch(() => {})
    },
    onEvent: (callback: Parameters<PlainSshApi['onEvent']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<PlainSshApi['onEvent']>[0]>[0]>(
        'plainSsh:event',
        callback
      )
  }
}

export default registration
