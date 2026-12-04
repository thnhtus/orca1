import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type PtyApi = PreloadApi['pty']

const registration: NamespaceRegistration = {
  namespace: 'pty',
  members: {
    spawn: (opts: Parameters<PtyApi['spawn']>[0]): ReturnType<PtyApi['spawn']> =>
      hostCall<Awaited<ReturnType<PtyApi['spawn']>>>('pty.spawn', opts),
    write: (id: string, data: string, _inputKind?: Parameters<PtyApi['write']>[2]): void => {
      void hostCall<null>('pty.write', { id, data })
    },
    resize: (id: string, cols: number, rows: number): void => {
      void hostCall<null>('pty.resize', { id, cols, rows })
    },
    kill: async (id: string, opts?: Parameters<PtyApi['kill']>[1]): Promise<void> => {
      await hostCall<null>('pty.kill', { id, ...opts })
    },
    signal: (id: string, signal: string): void => {
      void hostCall<null>('pty.signal', { id, signal })
    },
    getCwd: (id: string): Promise<string | null> => hostCall<string | null>('pty.getCwd', { id }),
    getSize: (id: string): ReturnType<PtyApi['getSize']> =>
      hostCall<Awaited<ReturnType<PtyApi['getSize']>>>('pty.getSize', { id }),
    hasPty: (id: string): ReturnType<PtyApi['hasPty']> =>
      hostCall<Awaited<ReturnType<PtyApi['hasPty']>>>('pty.hasPty', { id }),
    clearBuffer: (id: string): void => {
      void hostCall<null>('pty.clearBuffer', { id })
    },
    resetInputModes: (id: string): void => {
      void hostCall<null>('pty.resetInputModes', { id })
    },
    listSessions: (): ReturnType<PtyApi['listSessions']> =>
      hostCall<Awaited<ReturnType<PtyApi['listSessions']>>>('pty.list'),
    onData: (listener: Parameters<PtyApi['onData']>[0]) => hostSubscribe('pty:data', listener),
    onExit: (listener: Parameters<PtyApi['onExit']>[0]) => hostSubscribe('pty:exit', listener)
  }
}

export default registration
