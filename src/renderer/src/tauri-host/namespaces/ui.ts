import type { PreloadApi } from '../../../../preload/api-types'
import { assertClipboardTextWithinLimit } from '../../../../shared/clipboard/clipboard-text'
import type { FeatureInteractionId } from '../../../../shared/feature-education/interactions/feature-interaction-catalog'
import { isFeatureInteractionId } from '../../../../shared/feature-education/interactions/feature-interactions'
import { recordFeatureInteractionCounts } from '../../../../shared/feature-education/interactions/feature-interaction-recording'
import { normalizeJiraQuickFilterState } from '../../../../shared/jira/jira-quick-filters'
import {
  mutateJiraSavedFilterState,
  normalizeJiraSavedFilterState
} from '../../../../shared/jira/jira-saved-filters'
import { getDefaultUIState } from '../../../../shared/orca-profiles/constants'
import type { PersistedState } from '../../../../shared/orca-profiles/persisted-state-types'
import { JiraQuickFilterStateParam } from '../../../../shared/rpc-contract/jira/jira-quick-filter-params'
import { JiraSavedFilterMutationParam } from '../../../../shared/rpc-contract/jira/jira-saved-filter-params'
import { stripMainOwnedTelemetryMarkerFromUI } from '../../../../shared/ui-state/ui-interaction-merge'
import {
  applyPersistedUIUpdate,
  uiUpdateClearsProtectedSecret
} from '../../../../shared/ui-state/ui-update'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'
import { blobToBase64, uiCommandEventSubscriptions } from '../ui-command-events'

type UiApi = PreloadApi['ui']
type UiState = PersistedState['ui']
type TelemetryBuckets = NonNullable<PersistedState['featureInteractionTelemetryBuckets']>

let currentZoomLevel = 0

async function readStoredUi(): Promise<UiState> {
  const stored = await hostCall<Partial<UiState>>('ui.get')
  return { ...getDefaultUIState(), ...stripMainOwnedTelemetryMarkerFromUI(stored) }
}

function writeUi(nextUi: UiState, telemetryBuckets?: TelemetryBuckets): Promise<UiState> {
  return hostCall<UiState>('ui.setDocument', {
    ui: nextUi,
    ...(telemetryBuckets ? { featureInteractionTelemetryBuckets: telemetryBuckets } : {})
  })
}

async function setUi(updates: Partial<UiState>): Promise<void> {
  const currentUI = await readStoredUi()
  const { nextUI, changed } = applyPersistedUIUpdate({
    currentUI,
    previousUI: currentUI,
    updates,
    clearsProtectedSecret: uiUpdateClearsProtectedSecret(updates),
    persistActiveView: true
  })
  if (!changed) {
    return
  }
  await writeUi(nextUI)
}

async function recordFeatureInteraction(id: FeatureInteractionId): Promise<UiState> {
  if (!isFeatureInteractionId(id)) {
    throw new Error('invalid_feature_interaction_id')
  }
  const currentUI = await readStoredUi()
  const recording = recordFeatureInteractionCounts({
    featureInteractions: currentUI.featureInteractions,
    telemetryBuckets: await hostCall<TelemetryBuckets>('ui.getFeatureInteractionTelemetryBuckets'),
    id,
    now: Date.now()
  })
  const written = await writeUi(
    { ...currentUI, featureInteractions: recording.featureInteractions },
    recording.telemetryBuckets
  )
  return { ...getDefaultUIState(), ...stripMainOwnedTelemetryMarkerFromUI(written) }
}

const members = {
  ...uiCommandEventSubscriptions,
  get: () => readStoredUi(),
  set: (updates) => setUi(updates),
  setWithAck: (updates) => setUi(updates),
  recordFeatureInteraction: (id) => recordFeatureInteraction(id),
  getJiraQuickFilters: async () =>
    normalizeJiraQuickFilterState((await readStoredUi()).jiraQuickFilterState),
  setJiraQuickFilters: async (input) => {
    const state = normalizeJiraQuickFilterState(JiraQuickFilterStateParam.parse(input))
    await setUi({ jiraQuickFilterState: state })
    return state
  },
  getJiraSavedFilters: async () =>
    normalizeJiraSavedFilterState((await readStoredUi()).jiraSavedFilterState),
  mutateJiraSavedFilters: async (input) => {
    const mutation = JiraSavedFilterMutationParam.parse(input)
    const state = mutateJiraSavedFilterState((await readStoredUi()).jiraSavedFilterState, mutation)
    await setUi({ jiraSavedFilterState: state })
    return state
  },
  consumePendingOpenSettings: () => hostCall('ui.consumePendingOpenSettings'),
  consumePendingQuitAndStopAllSessions: () => hostCall('ui.consumePendingQuitAndStopAllSessions'),
  quitAfterStoppingAllSessions: () => hostCall('ui.quitAfterStoppingAllSessions'),
  consumePendingSkillShare: () => hostCall('ui.consumePendingSkillShare'),
  consumePendingBotLink: () => hostCall('ui.consumePendingBotLink'),
  consumePendingPluginInstallLink: () => hostCall('ui.consumePendingPluginInstallLink'),
  consumePendingMarkdownFileOpens: () => hostCall('ui.consumePendingMarkdownFileOpens'),
  replyTabCreate: (reply) => {
    void hostCall('ui.replyTabCreate', reply)
  },
  browserTabRequestsReady: () => {
    void hostCall('ui.browserTabRequestsReady')
  },
  replyRemoteCliBrowserScope: (reply) => {
    void hostCall('ui.replyRemoteCliBrowserScope', reply)
  },
  replyTabSetProfile: (reply) => {
    void hostCall('ui.replyTabSetProfile', reply)
  },
  replyTabClose: (reply) => {
    void hostCall('ui.replyTabClose', reply)
  },
  replyTerminalCreate: (reply) => {
    void hostCall('ui.replyTerminalCreate', reply)
  },
  replyAgentLaunchTabPublish: (reply) => {
    void hostCall('ui.replyAgentLaunchTabPublish', reply)
  },
  replyTerminalPaneReveal: (reply) => {
    void hostCall('ui.replyTerminalPaneReveal', reply)
  },
  replyAgentPaneActivity: (reply) => {
    void hostCall('ui.replyAgentPaneActivity', reply)
  },
  respondSessionTabClose: (response) => {
    void hostCall('ui.respondSessionTabClose', response)
  },
  replyTerminalPaneMoveToNewTab: (reply) => {
    void hostCall('ui.replyTerminalPaneMoveToNewTab', reply)
  },
  respondTerminalTabClose: (response) => {
    void hostCall('ui.respondTerminalTabClose', response)
  },
  respondProjectMovePause: (response) => {
    void hostCall('ui.respondProjectMovePause', response)
  },
  replySleepingAgentWake: (reply) => {
    void hostCall('ui.replySleepingAgentWake', reply)
  },
  notifySleepingMailAvailability: (paneKey, environmentId) => {
    void hostCall('ui.notifySleepingMailAvailability', { paneKey, environmentId })
  },
  requestSleepingMailSnapshot: () => {
    void hostCall('ui.requestSleepingMailSnapshot')
  },
  readClipboardText: async (options) =>
    assertClipboardTextWithinLimit(await hostCall<string>('ui.readClipboardText'), options),
  readClipboardLinkHtml: () => hostCall('ui.readClipboardLinkHtml'),
  readSelectionClipboardText: async (options) =>
    assertClipboardTextWithinLimit(
      await hostCall<string>('ui.readSelectionClipboardText'),
      options
    ),
  saveClipboardImageAsTempFile: async (args) => {
    if (!args) {
      return hostCall<string | null>('ui.saveClipboardImageAsTempFile')
    }
    const { eventImage, ...rest } = args
    const eventImageBase64 = eventImage ? await blobToBase64(eventImage) : undefined
    return hostCall<string | null>('ui.saveClipboardImageAsTempFile', {
      ...rest,
      eventImageBase64
    })
  },
  savePastedTextAsFile: (args) => hostCall('ui.savePastedTextAsFile', args),
  clipboardHasImage: () => hostCall('ui.clipboardHasImage'),
  readClipboardFilePaths: () => hostCall('ui.readClipboardFilePaths'),
  restoreNativeChatPastes: (paths) => hostCall('ui.restoreNativeChatPastes', { paths }),
  readClipboardImageThumbnail: () => hostCall('ui.readClipboardImageThumbnail'),
  writeClipboardText: async (text) => {
    await hostCall<null>('ui.writeClipboardText', { text })
  },
  writeTerminalClipboardText: async (text) => {
    await hostCall<null>('ui.writeClipboardText', { text })
  },
  writeSecretClipboardText: (text) => hostCall('ui.writeSecretClipboardText', { text }),
  writeSelectionClipboardText: async (text) => {
    await hostCall<null>('ui.writeSelectionClipboardText', { text })
  },
  writeClipboardImage: async (dataUrl) => {
    await hostCall<null>('ui.writeClipboardImage', { dataUrl })
  },
  performNativePaste: (options) => {
    void hostCall('ui.performNativePaste', options)
  },
  performNativeSelectionAction: (action) => {
    void hostCall('ui.performNativeSelectionAction', { action })
  },
  writeClipboardFile: (args) =>
    hostCall('ui.writeClipboardFile', typeof args === 'string' ? { filePath: args } : args),
  getZoomLevel: () => currentZoomLevel,
  setZoomLevel: (level) => {
    if (Number.isFinite(level)) {
      currentZoomLevel = Math.max(-5, Math.min(5, level))
      void hostCall<null>('ui.setZoomLevel', { level: currentZoomLevel })
    }
  },
  syncTrafficLights: (zoomFactor) => {
    void hostCall('ui.syncTrafficLights', { zoomFactor })
  },
  setMarkdownEditorFocused: (focused) => {
    void hostCall('ui.setMarkdownEditorFocused', { focused })
  },
  setRichMarkdownContextMenuTarget: (target) => {
    void hostCall('ui.setRichMarkdownContextMenuTarget', target)
  },
  markPlainTextContextMenuTarget: () => {
    void hostCall('ui.markPlainTextContextMenuTarget')
  },
  setTerminalInputFocused: (focused) => {
    void hostCall('ui.setTerminalInputFocused', { focused })
  },
  setFloatingFocus: (state) => {
    void hostCall('ui.setFloatingFocus', state)
  },
  setShortcutRecorderFocused: (focused) => {
    void hostCall('ui.setShortcutRecorderFocused', { focused })
  },
  minimize: () => {
    void hostCall('ui.minimize')
  },
  maximize: () => {
    void hostCall('ui.maximize')
  },
  isMaximized: () => hostCall('ui.isMaximized'),
  isWindowActive: () => hostCall('ui.isWindowActive'),
  requestClose: () => {
    void hostCall<null>('ui.requestClose')
  },
  popupMenu: () => {
    void hostCall('ui.popupMenu')
  },
  confirmWindowClose: () => {
    void hostCall<null>('ui.confirmWindowClose')
  },
  cancelWindowClose: () => {
    void hostCall<null>('ui.cancelWindowClose')
  },
  notifyWindowRevealed: () => {
    void hostCall<null>('ui.notifyWindowRevealed')
  }
} satisfies Required<UiApi>

const registration: NamespaceRegistration = {
  namespace: 'ui',
  members,
  smoke: async () => ({
    uiIsMaximized: await members.isMaximized(),
    uiIsWindowActive: await members.isWindowActive()
  })
}

export default registration
