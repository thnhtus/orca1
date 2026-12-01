import { normalizeGitGraphFilters } from '../git/history/git-graph-filters'
import { normalizeExplorerDisplayRootByWorktree } from '../file-listing/file-explorer-display-root'
import type { PersistedState } from '../orca-profiles/persisted-state-types'
import { getDefaultUIState } from '../orca-profiles/constants'
import { normalizeAgentActivityDisplayMode } from '../agent-status/presentation/agent-activity-display-mode'
import { normalizeWorktreeCardProperties } from '../worktree/row-display/card-properties'
import {
  normalizeWorkspaceStatuses,
  clampWorkspaceBoardColumnWidth,
  clampWorkspaceBoardOpacity
} from '../workspace/status/workspace-statuses'
import { normalizeUsagePercentageDisplay } from '../agent-usage/display/usage-percentage-display'
import { normalizeStatusBarUsageMode } from '../status-bar/status-bar-usage-mode'
import { normalizeStatusBarUsageFormat } from '../status-bar/status-bar-usage-format'
import { clampMarkdownTocPanelWidth } from '../editor/markdown/markdown-toc-panel-width'
import { normalizeSidebarBotsHeight } from '../sidebar-bots-height'
import { clampCombinedDiffFileTreeWidth } from '../source-control/diff/combined-diff-file-tree-width'
import {
  normalizeExecutionHostScope,
  normalizeVisibleExecutionHostIds,
  normalizeExecutionHostOrder
} from '../execution-host/execution-host'
import { workspaceHostScopeForVisibleHosts } from '../workspace-view/workspace-host-visibility'
import { normalizeManualRepoOrder } from '../repository/manual-repo-order'
import { normalizeBrowserPageZoomLevel } from '../browser/site-settings/browser-page-zoom'
import { normalizeFeatureTipIds } from '../feature-education/feature-tips'
import { normalizeContextualTourIds } from '../feature-education/contextual-tours/contextual-tours'
import { normalizeFeatureInteractions } from '../feature-education/interactions/feature-interactions'
import { mergeWorkspaceCleanupUIState } from '../workspace-cleanup/workspace-cleanup-ui-state'
import { persistedUIValuesEqual } from '../collections/persisted-ui-equality'
import {
  PROTECTED_SECRET_SLOT,
  type ProtectedSecretPersistence
} from '../secrets/protected-secret-persistence'
import {
  normalizeGroupBy,
  normalizeProjectOrderBy,
  normalizeNotificationsMutedByWorktree,
  normalizeRightSidebarExplorerView,
  normalizeRightSidebarTab,
  normalizeShowDotfilesByWorktree,
  normalizeSortBy
} from './ui-selection-normalization'
import {
  mergeContextualTourSeenIds,
  mergeFeatureTipSeenIds,
  mergeFeatureInteractions,
  stripMainOwnedTelemetryMarkerFromUI
} from './ui-interaction-merge'

export type UIUpdateOperations = {
  state: PersistedState
  removeRetainedBlob: (
    slot: Parameters<ProtectedSecretPersistence['removeRetainedBlob']>[0]
  ) => void
  setActiveView: (activeView: PersistedState['ui']['activeView'] | undefined) => boolean
  getUI: () => PersistedState['ui']
  scheduleSave: () => void
  notifyUIChanged: () => void
}

export type PersistedUIUpdateInput = {
  /** `state.ui` merged over the defaults, with main-owned markers stripped. */
  currentUI: PersistedState['ui']
  /** What `ui.get` answered before this update; used to skip no-op writes. */
  previousUI: PersistedState['ui']
  updates: Partial<PersistedState['ui']>
  /** A sealed secret looks empty in memory, so an explicit clear must bypass the equality check. */
  clearsProtectedSecret: boolean
  /** Hosts without an activeView sidecar persist it in the row itself. */
  persistActiveView?: boolean
}

export type PersistedUIUpdateResult = {
  nextUI: PersistedState['ui']
  /** False when the update changed nothing that should be written. */
  changed: boolean
}

/** Host-agnostic ui.set semantics; the Electron and Tauri hosts must not diverge here. */
export function uiUpdateClearsProtectedSecret(updates: Partial<PersistedState['ui']>): boolean {
  return 'browserKagiSessionLink' in updates && !updates.browserKagiSessionLink
}

export function applyPersistedUIUpdate(input: PersistedUIUpdateInput): PersistedUIUpdateResult {
  const { currentUI, previousUI, updates, clearsProtectedSecret, persistActiveView } = input
  const sanitizedUpdates = stripMainOwnedTelemetryMarkerFromUI(updates)
  const { activeView, ...durableUpdates } = sanitizedUpdates
  const nextActiveView = activeView ?? currentUI.activeView
  // Tauri has no activeView sidecar, so the row itself has to keep it.
  const activeViewPersisted = persistActiveView === true && activeView !== currentUI.activeView
  if (Object.keys(durableUpdates).length === 0 && !activeViewPersisted) {
    return { nextUI: currentUI, changed: false }
  }
  const nextRightSidebarTab =
    sanitizedUpdates.rightSidebarTab !== undefined
      ? normalizeRightSidebarTab(sanitizedUpdates.rightSidebarTab)
      : normalizeRightSidebarTab(currentUI.rightSidebarTab)
  const nextRightSidebarExplorerView =
    sanitizedUpdates.rightSidebarExplorerView !== undefined
      ? normalizeRightSidebarExplorerView(
          sanitizedUpdates.rightSidebarExplorerView,
          nextRightSidebarTab
        )
      : sanitizedUpdates.rightSidebarTab === 'search'
        ? 'search'
        : normalizeRightSidebarExplorerView(currentUI.rightSidebarExplorerView, nextRightSidebarTab)
  const nextVisibleWorkspaceHostIds = normalizeVisibleExecutionHostIds(
    sanitizedUpdates.visibleWorkspaceHostIds !== undefined
      ? sanitizedUpdates.visibleWorkspaceHostIds
      : currentUI.visibleWorkspaceHostIds
  )
  const nextUI = {
    ...currentUI,
    ...durableUpdates,
    workspaceCleanup: mergeWorkspaceCleanupUIState(
      currentUI.workspaceCleanup,
      durableUpdates.workspaceCleanup
    ),
    groupBy: durableUpdates.groupBy
      ? normalizeGroupBy(durableUpdates.groupBy)
      : normalizeGroupBy(currentUI.groupBy),
    sortBy: durableUpdates.sortBy
      ? normalizeSortBy(durableUpdates.sortBy)
      : normalizeSortBy(currentUI.sortBy),
    projectOrderBy: sanitizedUpdates.projectOrderBy
      ? normalizeProjectOrderBy(sanitizedUpdates.projectOrderBy)
      : normalizeProjectOrderBy(currentUI.projectOrderBy),
    activeView: persistActiveView ? nextActiveView : currentUI.activeView,
    rightSidebarTab: nextRightSidebarTab,
    rightSidebarExplorerView: nextRightSidebarExplorerView,
    worktreeCardProperties:
      sanitizedUpdates.worktreeCardProperties !== undefined
        ? normalizeWorktreeCardProperties(sanitizedUpdates.worktreeCardProperties)
        : normalizeWorktreeCardProperties(currentUI.worktreeCardProperties),
    agentActivityDisplayMode:
      sanitizedUpdates.agentActivityDisplayMode !== undefined
        ? normalizeAgentActivityDisplayMode(sanitizedUpdates.agentActivityDisplayMode)
        : normalizeAgentActivityDisplayMode(currentUI.agentActivityDisplayMode),
    workspaceStatuses:
      sanitizedUpdates.workspaceStatuses !== undefined
        ? normalizeWorkspaceStatuses(sanitizedUpdates.workspaceStatuses)
        : normalizeWorkspaceStatuses(currentUI.workspaceStatuses),
    workspaceBoardOpacity: clampWorkspaceBoardOpacity(
      sanitizedUpdates.workspaceBoardOpacity ?? currentUI.workspaceBoardOpacity
    ),
    workspaceBoardColumnWidth: clampWorkspaceBoardColumnWidth(
      sanitizedUpdates.workspaceBoardColumnWidth ?? currentUI.workspaceBoardColumnWidth
    ),
    // An explicit null is the double-click reset, so it must not fall back to the saved height.
    sidebarBotsHeight:
      normalizeSidebarBotsHeight(
        sanitizedUpdates.sidebarBotsHeight !== undefined
          ? sanitizedUpdates.sidebarBotsHeight
          : currentUI.sidebarBotsHeight
      ) ?? undefined,
    sidebarProjectsFirst:
      (sanitizedUpdates.sidebarProjectsFirst ?? currentUI.sidebarProjectsFirst) === true,
    syncTaskStatusFromWorkspaceBoard:
      sanitizedUpdates.syncTaskStatusFromWorkspaceBoard !== undefined
        ? sanitizedUpdates.syncTaskStatusFromWorkspaceBoard === true
        : currentUI.syncTaskStatusFromWorkspaceBoard === true,
    usagePercentageDisplay: normalizeUsagePercentageDisplay(
      sanitizedUpdates.usagePercentageDisplay ?? currentUI.usagePercentageDisplay
    ),
    statusBarUsageMode: normalizeStatusBarUsageMode(
      sanitizedUpdates.statusBarUsageMode ?? currentUI.statusBarUsageMode
    ),
    statusBarUsageFormat: normalizeStatusBarUsageFormat(
      sanitizedUpdates.statusBarUsageFormat ?? currentUI.statusBarUsageFormat
    ),
    markdownTocPanelWidth: clampMarkdownTocPanelWidth(
      sanitizedUpdates.markdownTocPanelWidth ?? currentUI.markdownTocPanelWidth
    ),
    combinedDiffFileTreeWidth: clampCombinedDiffFileTreeWidth(
      sanitizedUpdates.combinedDiffFileTreeWidth ?? currentUI.combinedDiffFileTreeWidth
    ),
    visibleWorkspaceHostIds: nextVisibleWorkspaceHostIds,
    // Paired clients may write only visible hosts; derive scope so all-hosts cannot override them.
    ...(sanitizedUpdates.visibleWorkspaceHostIds !== undefined &&
    sanitizedUpdates.workspaceHostScope === undefined
      ? {
          workspaceHostScope: workspaceHostScopeForVisibleHosts(
            nextVisibleWorkspaceHostIds,
            normalizeExecutionHostScope(currentUI.workspaceHostScope)
          )
        }
      : {}),
    agentsVisibleHostIds:
      sanitizedUpdates.agentsVisibleHostIds !== undefined
        ? normalizeVisibleExecutionHostIds(sanitizedUpdates.agentsVisibleHostIds)
        : normalizeVisibleExecutionHostIds(currentUI.agentsVisibleHostIds),
    workspaceHostOrder:
      sanitizedUpdates.workspaceHostOrder !== undefined
        ? normalizeExecutionHostOrder(sanitizedUpdates.workspaceHostOrder)
        : normalizeExecutionHostOrder(currentUI.workspaceHostOrder),
    manualRepoOrder:
      sanitizedUpdates.manualRepoOrder !== undefined
        ? normalizeManualRepoOrder(sanitizedUpdates.manualRepoOrder)
        : normalizeManualRepoOrder(currentUI.manualRepoOrder),
    browserDefaultZoomLevel: normalizeBrowserPageZoomLevel(
      sanitizedUpdates.browserDefaultZoomLevel ?? currentUI.browserDefaultZoomLevel
    ),
    explorerDisplayRootByWorktree:
      sanitizedUpdates.explorerDisplayRootByWorktree !== undefined
        ? normalizeExplorerDisplayRootByWorktree(sanitizedUpdates.explorerDisplayRootByWorktree)
        : normalizeExplorerDisplayRootByWorktree(currentUI.explorerDisplayRootByWorktree),
    gitGraphFiltersByWorktree:
      sanitizedUpdates.gitGraphFiltersByWorktree !== undefined
        ? normalizeGitGraphFilters(sanitizedUpdates.gitGraphFiltersByWorktree)
        : currentUI.gitGraphFiltersByWorktree,
    showDotfilesByWorktree:
      sanitizedUpdates.showDotfilesByWorktree !== undefined
        ? normalizeShowDotfilesByWorktree(sanitizedUpdates.showDotfilesByWorktree)
        : normalizeShowDotfilesByWorktree(currentUI.showDotfilesByWorktree),
    notificationsMutedByWorktree:
      sanitizedUpdates.notificationsMutedByWorktree !== undefined
        ? normalizeNotificationsMutedByWorktree(sanitizedUpdates.notificationsMutedByWorktree)
        : normalizeNotificationsMutedByWorktree(currentUI.notificationsMutedByWorktree),
    // Union dismissals so stale clients cannot revive one-time tips.
    featureTipsSeenIds:
      sanitizedUpdates.featureTipsSeenIds !== undefined
        ? mergeFeatureTipSeenIds(currentUI.featureTipsSeenIds, sanitizedUpdates.featureTipsSeenIds)
        : normalizeFeatureTipIds(currentUI.featureTipsSeenIds),
    // Union seen tours across stale renderer and paired-client snapshots.
    contextualToursSeenIds:
      sanitizedUpdates.contextualToursSeenIds !== undefined
        ? mergeContextualTourSeenIds(
            currentUI.contextualToursSeenIds,
            sanitizedUpdates.contextualToursSeenIds
          )
        : normalizeContextualTourIds(currentUI.contextualToursSeenIds),
    // Merge runtime interactions so stale renderer saves cannot erase them.
    featureInteractions:
      sanitizedUpdates.featureInteractions !== undefined
        ? mergeFeatureInteractions(
            currentUI.featureInteractions,
            sanitizedUpdates.featureInteractions
          )
        : normalizeFeatureInteractions(currentUI.featureInteractions)
  }
  // A sealed secret looks empty in memory; an explicit clear must still reach disk.
  if (!clearsProtectedSecret && persistedUIValuesEqual(previousUI, nextUI)) {
    return { nextUI: currentUI, changed: false }
  }
  return { nextUI, changed: true }
}

export function updatePersistedUI(
  operations: UIUpdateOperations,
  updates: Partial<PersistedState['ui']>
): void {
  const clearsProtectedSecret = uiUpdateClearsProtectedSecret(updates)
  if (clearsProtectedSecret) {
    operations.removeRetainedBlob(PROTECTED_SECRET_SLOT.browserKagiSessionLink)
  }
  const { activeView, ...durableUpdates } = stripMainOwnedTelemetryMarkerFromUI(updates)
  const currentUI = {
    ...getDefaultUIState(),
    ...stripMainOwnedTelemetryMarkerFromUI(operations.state.ui)
  }
  const previousUI = {
    ...operations.getUI(),
    // Keep the legacy activeView for downgrade compatibility; the profile sidecar is authoritative.
    activeView: currentUI.activeView
  }
  const activeViewChanged = operations.setActiveView(activeView)
  if (Object.keys(durableUpdates).length === 0) {
    if (activeViewChanged) {
      operations.notifyUIChanged()
    }
    return
  }
  const { nextUI, changed } = applyPersistedUIUpdate({
    currentUI,
    previousUI,
    updates,
    clearsProtectedSecret
  })
  if (!changed) {
    if (activeViewChanged) {
      operations.notifyUIChanged()
    }
    return
  }
  operations.state.ui = nextUI
  operations.scheduleSave()
  operations.notifyUIChanged()
}
