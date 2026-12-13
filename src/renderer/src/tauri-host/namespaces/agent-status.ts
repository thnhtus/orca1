import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type AgentStatusApi = PreloadApi['agentStatus']

const registration: NamespaceRegistration = {
  namespace: 'agentStatus',
  members: {
    onSet: (callback: Parameters<AgentStatusApi['onSet']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<AgentStatusApi['onSet']>[0]>[0]>(
        'agentStatus:set',
        callback
      ),
    onClear: (callback: Parameters<AgentStatusApi['onClear']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<AgentStatusApi['onClear']>[0]>[0]>(
        'agentStatus:clear',
        callback
      ),
    getSnapshot: () =>
      hostCall<Awaited<ReturnType<AgentStatusApi['getSnapshot']>>>('agentStatus.getSnapshot'),
    inferInterrupt: (request: Parameters<AgentStatusApi['inferInterrupt']>[0]) =>
      hostCall<Awaited<ReturnType<AgentStatusApi['inferInterrupt']>>>(
        'agentStatus.inferInterrupt',
        request
      ),
    inferQuestionAnswered: (request: Parameters<AgentStatusApi['inferQuestionAnswered']>[0]) =>
      hostCall<Awaited<ReturnType<AgentStatusApi['inferQuestionAnswered']>>>(
        'agentStatus.inferQuestionAnswered',
        request
      ),
    hasVerifiableAgentProcess: (
      paneKey: Parameters<NonNullable<AgentStatusApi['hasVerifiableAgentProcess']>>[0]
    ) =>
      hostCall<Awaited<ReturnType<NonNullable<AgentStatusApi['hasVerifiableAgentProcess']>>>>(
        'agentStatus.hasVerifiableAgentProcess',
        { paneKey }
      ),
    onMigrationUnsupported: (
      callback: Parameters<AgentStatusApi['onMigrationUnsupported']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<AgentStatusApi['onMigrationUnsupported']>[0]>[0]>(
        'agentStatus:migrationUnsupported',
        callback
      ),
    onMigrationUnsupportedClear: (
      callback: Parameters<AgentStatusApi['onMigrationUnsupportedClear']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<AgentStatusApi['onMigrationUnsupportedClear']>[0]>[0]>(
        'agentStatus:migrationUnsupportedClear',
        callback
      ),
    onLegacyWorkerTerminalRecovery: (
      callback: Parameters<AgentStatusApi['onLegacyWorkerTerminalRecovery']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<AgentStatusApi['onLegacyWorkerTerminalRecovery']>[0]>[0]>(
        'agentStatus:legacyWorkerTerminalRecovery',
        callback
      ),
    onRestartOffersChanged: (
      callback: Parameters<NonNullable<AgentStatusApi['onRestartOffersChanged']>>[0]
    ): (() => void) => hostSubscribe<void>('agentStatus:restartOffersChanged', callback),
    hasRestartOffers: () =>
      hostCall<Awaited<ReturnType<NonNullable<AgentStatusApi['hasRestartOffers']>>>>(
        'agentStatus.hasRestartOffers'
      ),
    getMigrationUnsupportedSnapshot: () =>
      hostCall<Awaited<ReturnType<AgentStatusApi['getMigrationUnsupportedSnapshot']>>>(
        'agentStatus.getMigrationUnsupportedSnapshot'
      ),
    drop: (paneKey: Parameters<AgentStatusApi['drop']>[0]): void => {
      void hostCall<void>('agentStatus.drop', { paneKey }).catch(() => {})
    },
    dropPersisted: (identity: Parameters<AgentStatusApi['dropPersisted']>[0]): void => {
      void hostCall<void>('agentStatus.dropPersisted', identity).catch(() => {})
    },
    dropPersistedBatch: (
      identities: Parameters<NonNullable<AgentStatusApi['dropPersistedBatch']>>[0]
    ): void => {
      void hostCall<void>('agentStatus.dropPersistedBatch', { identities }).catch(() => {})
    },
    reconcileEndedProcess: (
      paneKey: Parameters<AgentStatusApi['reconcileEndedProcess']>[0]
    ): void => {
      void hostCall<void>('agentStatus.reconcileEndedProcess', { paneKey }).catch(() => {})
    },
    dropByTabPrefix: (tabId: Parameters<AgentStatusApi['dropByTabPrefix']>[0]): void => {
      void hostCall<void>('agentStatus.dropByTabPrefix', { tabId }).catch(() => {})
    },
    retirePaneAuthority: (
      paneKey: Parameters<AgentStatusApi['retirePaneAuthority']>[0],
      retirementId?: Parameters<AgentStatusApi['retirePaneAuthority']>[1]
    ): void => {
      void hostCall<void>('agentStatus.retirePaneAuthority', { paneKey, retirementId }).catch(
        () => {}
      )
    },
    restorePaneAuthority: (
      paneKey: Parameters<AgentStatusApi['restorePaneAuthority']>[0]
    ): void => {
      void hostCall<void>('agentStatus.restorePaneAuthority', { paneKey }).catch(() => {})
    },
    transferPaneAuthority: (args: Parameters<AgentStatusApi['transferPaneAuthority']>[0]): void => {
      void hostCall<void>('agentStatus.transferPaneAuthority', args).catch(() => {})
    },
    publishListVerdicts: (
      update: Parameters<NonNullable<AgentStatusApi['publishListVerdicts']>>[0]
    ): void => {
      void hostCall<void>('agentStatus.publishListVerdicts', { update }).catch(() => {})
    }
  }
}

export default registration
