import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type PtyApi = PreloadApi['pty']

let ptyDataListenerCount = 0

const management = {
  asyncIoHealth: () => hostCall('pty.managementAsyncIoHealth'),
  listSessions: () => hostCall('pty.managementListSessions'),
  killAll: () => hostCall('pty.managementKillAll'),
  killOne: (args) => hostCall('pty.managementKillOne', args),
  restart: () => hostCall('pty.managementRestart'),
  macTccAttribution: () => hostCall('pty.managementMacTccAttribution'),
  resetFolderAccess: () => hostCall('pty.managementResetFolderAccess'),
  severedDaemon: () => hostCall('pty.managementSeveredDaemon'),
  restartSeveredDaemon: (expected) => hostCall('pty.managementRestartSeveredDaemon', expected)
} satisfies Required<PtyApi['management']>

const members = {
  spawn: (opts) => hostCall('pty.spawn', opts),
  write: (id, data, inputKind) => {
    void hostCall<null>('pty.write', { id, data, inputKind })
  },
  noteUserInput: () => {
    void hostCall<null>('pty.noteUserInput')
  },
  writeAccepted: (id, data, inputKind, options) =>
    hostCall('pty.writeAccepted', { id, data, inputKind, ...options }),
  onWriteUnavailable: (callback) => hostSubscribe('pty:writeUnavailable', callback),
  resize: (id, cols, rows) => {
    void hostCall<null>('pty.resize', { id, cols, rows })
  },
  claimViewport: (id, cols, rows) => {
    void hostCall<null>('pty.claimViewport', { id, cols, rows })
  },
  getTerminalAttention: (ids) => hostCall('pty.getTerminalAttention', { ids }),
  reportGeometry: (id, cols, rows) => {
    void hostCall<null>('pty.reportGeometry', { id, cols, rows })
  },
  signal: (id, signal) => {
    void hostCall<null>('pty.signal', { id, signal })
  },
  clearBuffer: (id) => {
    void hostCall<null>('pty.clearBuffer', { id })
  },
  resetInputModes: (id) => {
    void hostCall<null>('pty.resetInputModes', { id })
  },
  killFenced: (request) => hostCall('pty.killFenced', request),
  kill: async (id, opts) => {
    await hostCall<null>('pty.kill', { id, ...opts })
  },
  sleepAdmitted: (id, paneKey) => hostCall('pty.sleepAdmitted', { id, paneKey }),
  ackColdRestore: (id, pane) => {
    void hostCall<null>('pty.ackColdRestore', { id, pane })
  },
  ackHiddenOutputRestoreApplied: (id, hiddenDropEpisode) => {
    void hostCall<null>('pty.ackHiddenOutputRestoreApplied', { id, hiddenDropEpisode })
  },
  ackData: (id, charCount, processedChars) => {
    void hostCall<null>('pty.ackData', { id, charCount, processedChars })
  },
  onDeliveryResyncRequest: (callback) => hostSubscribe('pty:deliveryResyncRequest', callback),
  respondDeliveryResync: (payload) => {
    void hostCall<null>('pty.respondDeliveryResync', payload)
  },
  reportRendererDeliveryState: (report) => hostCall('pty.reportRendererDeliveryState', report),
  getPtyDataListenerCount: () => ptyDataListenerCount,
  rendererDispatcherReady: () => {
    void hostCall<null>('pty.rendererDispatcherReady')
  },
  setActiveRendererPty: (id, active) => {
    void hostCall<null>('pty.setActiveRendererPty', { id, active })
  },
  setRendererPtyVisible: (id, visible) => {
    void hostCall<null>('pty.setRendererPtyVisible', { id, visible })
  },
  setHiddenRendererPty: (id, hidden, retainGraphics) => {
    void hostCall<null>('pty.setHiddenRendererPty', { id, hidden, retainGraphics })
  },
  setPtyDeliveryInterest: (id, interested) => {
    void hostCall<null>('pty.setPtyDeliveryInterest', { id, interested })
  },
  publishTerminalViewAttributes: (attributes) => {
    void hostCall<null>('pty.publishTerminalViewAttributes', attributes)
  },
  hasChildProcesses: (id) => hostCall('pty.hasChildProcesses', { id }),
  getForegroundProcess: (id) => hostCall('pty.getForegroundProcess', { id }),
  inspectProcess: (id, options) => hostCall('pty.inspectProcess', { id, ...options }),
  confirmForegroundProcess: (id) => hostCall('pty.confirmForegroundProcess', { id }),
  isCodexOnSharedServer: (id) => hostCall('pty.isCodexOnSharedServer', { id }),
  disableCodexSharedServerAutoStart: (id) =>
    hostCall('pty.disableCodexSharedServerAutoStart', { id }),
  stopCodexSharedServer: (id) => hostCall('pty.stopCodexSharedServer', { id }),
  openedBeforeClaudeAccounts: (id, target) =>
    hostCall('pty.openedBeforeClaudeAccounts', { id, target }),
  claudeDiffPanelMayAutoOpen: (id, target) =>
    hostCall('pty.claudeDiffPanelMayAutoOpen', { id, target }),
  readNewerDaemonHeldScreen: (sessionId) =>
    hostCall('pty.readNewerDaemonHeldScreen', { sessionId }),
  reopenNewerDaemonTerminals: () => hostCall('pty.reopenNewerDaemonTerminals'),
  getCwd: async (id) => (await hostCall<string | null>('pty.getCwd', { id })) ?? '',
  getSize: (id) => hostCall('pty.getSize', { id }),
  listSessions: (scope, admission) => hostCall('pty.list', { scope, admission }),
  getAuthoritativeBufferSnapshotCapabilities: (ids) =>
    hostCall('pty.getAuthoritativeBufferSnapshotCapabilities', { ids }),
  getGoneSessionIds: (ids) => hostCall('pty.getGoneSessionIds', { ids }),
  hasPty: (id) => hostCall('pty.hasPty', { id }),
  moveLeafToNewTab: (request) => hostCall('pty.moveLeafToNewTab', request),
  getMainBufferSnapshot: (id, opts) => hostCall('pty.getMainBufferSnapshot', { id, opts }),
  getRendererDeliveryDebugSnapshot: () => hostCall('pty.getRendererDeliveryDebugSnapshot'),
  resetRendererDeliveryDebug: () => hostCall('pty.resetRendererDeliveryDebug'),
  onData: (listener) => {
    ptyDataListenerCount += 1
    let active = true
    const unsubscribe = hostSubscribe('pty:data', listener)
    return () => {
      if (active) {
        active = false
        ptyDataListenerCount = Math.max(0, ptyDataListenerCount - 1)
      }
      unsubscribe()
    }
  },
  onReplay: (callback) => hostSubscribe('pty:replay', callback),
  onModelRestoreNeeded: (callback) => hostSubscribe('pty:modelRestoreNeeded', callback),
  onHiddenOutputActivity: (callback) => hostSubscribe('pty:hiddenOutputActivity', callback),
  onSideEffect: (callback) => hostSubscribe('pty:sideEffect', callback),
  getSideEffectSnapshot: (id) => hostCall('pty.getSideEffectSnapshot', { id }),
  onExit: (listener) => hostSubscribe('pty:exit', listener),
  onSpawned: (callback) => hostSubscribe('pty:spawned', callback),
  onSerializeBufferRequest: (callback) => hostSubscribe('pty:serializeBufferRequest', callback),
  onClearBufferRequest: (callback) => hostSubscribe('pty:clearBufferRequest', callback),
  onResetInputModesRequest: (callback) => hostSubscribe('pty:resetInputModesRequest', callback),
  sendSerializedBuffer: (requestId, snapshot) => {
    void hostCall<null>('pty.sendSerializedBuffer', { requestId, snapshot })
  },
  declarePendingPaneSerializer: (paneKey) =>
    hostCall('pty.declarePendingPaneSerializer', { paneKey }),
  settlePaneSerializer: (paneKey, gen) => hostCall('pty.settlePaneSerializer', { paneKey, gen }),
  clearPendingPaneSerializer: (paneKey, gen) =>
    hostCall('pty.clearPendingPaneSerializer', { paneKey, gen }),
  reportRendererSerializerReady: (ptyId) =>
    hostCall('pty.reportRendererSerializerReady', { ptyId }),
  management
} satisfies Required<PtyApi>

const registration: NamespaceRegistration = {
  namespace: 'pty',
  members
}

export default registration
