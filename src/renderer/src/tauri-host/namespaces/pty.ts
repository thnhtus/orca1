import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type PtyApi = PreloadApi['pty']

const registration: NamespaceRegistration = {
  namespace: 'pty',
  members: {
    write: (id: string, data: string): void => {
      void hostCall<null>('pty.write', { id, data })
    },
    resize: (id: string, cols: number, rows: number): void => {
      void hostCall<null>('pty.resize', { id, cols, rows })
    },
    kill: async (id: string): Promise<void> => {
      await hostCall<null>('pty.kill', { id })
    },
    signal: (id: string, signal: string): void => {
      void hostCall<null>('pty.signal', { id, signal })
    },
    getCwd: (id: string): Promise<string | null> => hostCall<string | null>('pty.getCwd', { id }),
    listSessions: (): ReturnType<PtyApi['listSessions']> =>
      hostCall<Awaited<ReturnType<PtyApi['listSessions']>>>('pty.list'),
    onData: (listener: (payload: { id: string; data: string }) => void) =>
      hostSubscribe('pty:data', listener),
    onExit: (listener: (payload: { id: string; code: number }) => void) =>
      hostSubscribe('pty:exit', listener)
  }
}

export default registration
