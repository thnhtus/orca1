import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type WslMoveApi = PreloadApi['wslMove']

const registration: NamespaceRegistration = {
  namespace: 'wslMove',
  members: {
    preview: (request: Parameters<WslMoveApi['preview']>[0]) =>
      hostCall<Awaited<ReturnType<WslMoveApi['preview']>>>('wslMove.preview', request),
    start: (request: Parameters<WslMoveApi['start']>[0]) =>
      hostCall<Awaited<ReturnType<WslMoveApi['start']>>>('wslMove.start', request),
    listUnfinished: () =>
      hostCall<Awaited<ReturnType<WslMoveApi['listUnfinished']>>>('wslMove.listUnfinished'),
    isRunning: () => hostCall<Awaited<ReturnType<WslMoveApi['isRunning']>>>('wslMove.isRunning'),
    cancel: (distro: Parameters<WslMoveApi['cancel']>[0]) =>
      hostCall<Awaited<ReturnType<WslMoveApi['cancel']>>>('wslMove.cancel', { distro }),
    onProgress: (listener: Parameters<WslMoveApi['onProgress']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<WslMoveApi['onProgress']>[0]>[0]>(
        'wslMove:progress',
        listener
      ),
    listPendingRendererRewrites: () =>
      hostCall<Awaited<ReturnType<WslMoveApi['listPendingRendererRewrites']>>>(
        'wslMove.listPendingRendererRewrites'
      ),
    recordStoreRewritten: (request: Parameters<WslMoveApi['recordStoreRewritten']>[0]) =>
      hostCall<Awaited<ReturnType<WslMoveApi['recordStoreRewritten']>>>(
        'wslMove.recordStoreRewritten',
        request
      ),
    useProjectHereAgain: (project: Parameters<WslMoveApi['useProjectHereAgain']>[0]) =>
      hostCall<Awaited<ReturnType<WslMoveApi['useProjectHereAgain']>>>(
        'wslMove.useProjectHereAgain',
        project
      ),
    listOrchestrator: () =>
      hostCall<Awaited<ReturnType<WslMoveApi['listOrchestrator']>>>('wslMove.listOrchestrator'),
    orchestratorUserAction: (request: Parameters<WslMoveApi['orchestratorUserAction']>[0]) =>
      hostCall<Awaited<ReturnType<WslMoveApi['orchestratorUserAction']>>>(
        'wslMove.orchestratorUserAction',
        request
      ),
    orchestratorProjectOpened: (distro: Parameters<WslMoveApi['orchestratorProjectOpened']>[0]) =>
      hostCall<Awaited<ReturnType<WslMoveApi['orchestratorProjectOpened']>>>(
        'wslMove.orchestratorProjectOpened',
        { distro }
      ),
    onOrchestratorStatus: (
      listener: Parameters<WslMoveApi['onOrchestratorStatus']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<WslMoveApi['onOrchestratorStatus']>[0]>[0]>(
        'wslMove:orchestratorStatus',
        listener
      ),
    onOrchestratorSleptPanesRequest: (
      listener: Parameters<WslMoveApi['onOrchestratorSleptPanesRequest']>[0]
    ): (() => void) =>
      hostSubscribe<{ requestId: string }>('wslMove:orchestratorSleptPanesRequest', (payload) => {
        listener(payload.requestId)
      }),
    answerOrchestratorSleptPanes: (
      requestId: Parameters<WslMoveApi['answerOrchestratorSleptPanes']>[0],
      sleptPanes: Parameters<WslMoveApi['answerOrchestratorSleptPanes']>[1]
    ) =>
      hostCall<Awaited<ReturnType<WslMoveApi['answerOrchestratorSleptPanes']>>>(
        'wslMove.answerOrchestratorSleptPanes',
        { requestId, sleptPanes }
      )
  }
}

export default registration
