import type { PersistedState } from '../../../../shared/orca-profiles/persisted-state-types'
import { getDefaultUIState } from '../../../../shared/orca-profiles/constants'
import {
  applyPersistedUIUpdate,
  uiUpdateClearsProtectedSecret
} from '../../../../shared/ui-state/ui-update'
import { stripMainOwnedTelemetryMarkerFromUI } from '../../../../shared/ui-state/ui-interaction-merge'
import {
  isFeatureInteractionId,
  type FeatureInteractionState
} from '../../../../shared/feature-education/interactions/feature-interactions'
import { recordFeatureInteractionCounts } from '../../../../shared/feature-education/interactions/feature-interaction-recording'
import type { FeatureInteractionId } from '../../../../shared/feature-education/interactions/feature-interaction-catalog'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type UiState = PersistedState['ui']

/** The host stores the raw `ui` row; defaults and normalizers stay in shared TS for parity. */
async function readStoredUi(): Promise<UiState> {
  const stored = await hostCall<Partial<UiState>>('ui.get')
  return { ...getDefaultUIState(), ...stripMainOwnedTelemetryMarkerFromUI(stored) }
}

type TelemetryBuckets = NonNullable<PersistedState['featureInteractionTelemetryBuckets']>

/** One call writes both rows: a half-applied pair would report a bucket the profile never counted. */
function writeUi(nextUi: UiState, telemetryBuckets?: TelemetryBuckets): Promise<UiState> {
  return hostCall<UiState>('ui.setDocument', {
    ui: nextUi,
    ...(telemetryBuckets ? { featureInteractionTelemetryBuckets: telemetryBuckets } : {})
  })
}

async function setUi(updates: Partial<UiState>): Promise<void> {
  const currentUI = await readStoredUi()
  // Tauri has no activeView sidecar, so the row itself has to keep the active view.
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
    telemetryBuckets: await readTelemetryBuckets(),
    id,
    now: Date.now()
  })
  const nextUI: UiState = {
    ...currentUI,
    featureInteractions: recording.featureInteractions as FeatureInteractionState
  }
  const written = await writeUi(nextUI, recording.telemetryBuckets)
  return { ...getDefaultUIState(), ...stripMainOwnedTelemetryMarkerFromUI(written) }
}

/** Older profiles have no bucket row yet, which is the same as "nothing reported". */
async function readTelemetryBuckets(): Promise<TelemetryBuckets> {
  return hostCall<TelemetryBuckets>('ui.getFeatureInteractionTelemetryBuckets')
}

const registration: NamespaceRegistration = {
  namespace: 'ui',
  members: {
    get: () => readStoredUi(),
    set: (updates: Partial<UiState>) => setUi(updates),
    // Why: the Electron route answers `ui:set` for both, so the ack variant cannot drift here.
    setWithAck: (updates: Partial<UiState>) => setUi(updates),
    recordFeatureInteraction: (id: FeatureInteractionId) => recordFeatureInteraction(id),
    onStateChanged: (listener: (state: unknown) => void) =>
      hostSubscribe('ui:stateChanged', listener)
  }
}

export default registration
