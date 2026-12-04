import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type TerminalPreviewApi = PreloadApi['terminalPreview']

const registration: NamespaceRegistration = {
  namespace: 'terminalPreview',
  members: {
    connect: (
      ptyId: Parameters<TerminalPreviewApi['connect']>[0],
      opts?: Parameters<TerminalPreviewApi['connect']>[1]
    ) =>
      hostCall<Awaited<ReturnType<TerminalPreviewApi['connect']>>>('terminalPreview.connect', {
        ptyId,
        opts
      }),
    input: (
      ptyId: Parameters<TerminalPreviewApi['input']>[0],
      data: Parameters<TerminalPreviewApi['input']>[1]
    ) =>
      hostCall<boolean>('terminalPreview.input', {
        ptyId,
        data
      }),
    fit: (
      ptyId: Parameters<TerminalPreviewApi['fit']>[0],
      cols: Parameters<TerminalPreviewApi['fit']>[1],
      rows: Parameters<TerminalPreviewApi['fit']>[2]
    ) =>
      hostCall<Awaited<ReturnType<TerminalPreviewApi['fit']>>>('terminalPreview.fit', {
        ptyId,
        cols,
        rows
      }),
    ack: async (
      ptyId: Parameters<TerminalPreviewApi['ack']>[0],
      bytes: Parameters<TerminalPreviewApi['ack']>[1]
    ): Promise<void> => {
      await hostCall<null>('terminalPreview.ack', { ptyId, bytes })
    },
    unsubscribe: async (ptyId: Parameters<TerminalPreviewApi['unsubscribe']>[0]): Promise<void> => {
      await hostCall<null>('terminalPreview.unsubscribe', { ptyId })
    },
    onData: (callback: Parameters<TerminalPreviewApi['onData']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<TerminalPreviewApi['onData']>[0]>[0]>(
        'terminalPreview:data',
        callback
      )
  }
}

export default registration
