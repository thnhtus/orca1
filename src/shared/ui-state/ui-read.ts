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
  normalizeVisibleExecutionHostIds,
  normalizeExecutionHostOrder
} from '../execution-host/execution-host'
import { normalizeManualRepoOrder } from '../repository/manual-repo-order'
import { normalizeBrowserPageZoomLevel } from '../browser/site-settings/browser-page-zoom'
import { normalizeFeatureTipIds } from '../feature-education/feature-tips'
import { normalizeContextualTourIds } from '../feature-education/contextual-tours/contextual-tours'
import { normalizeFeatureInteractions } from '../feature-education/interactions/feature-interactions'
import {
  normalizeGroupBy,
  normalizeProjectOrderBy,
  normalizeNotificationsMutedByWorktree,
  normalizeRightSidebarExplorerView,
  normalizeRightSidebarTab,
  normalizeShowDotfilesByWorktree,
  normalizeSortBy
} from './ui-selection-normalization'
import { stripMainOwnedTelemetryMarkerFromUI } from './ui-interaction-merge'

export function getPersistedUI(
  state: PersistedState,
  activeView: PersistedState['ui']['activeView']
): PersistedState['ui'] {
  const uiState = stripMainOwnedTelemetryMarkerFromUI(state.ui)
  return {
    ...getDefaultUIState(),
    ...uiState,
    groupBy: normalizeGroupBy(state.ui?.groupBy),
    sortBy: normalizeSortBy(state.ui?.sortBy),
    projectOrderBy: normalizeProjectOrderBy(state.ui?.projectOrderBy),
    rightSidebarTab: normalizeRightSidebarTab(state.ui?.rightSidebarTab),
    rightSidebarExplorerView: normalizeRightSidebarExplorerView(
      state.ui?.rightSidebarExplorerView,
      state.ui?.rightSidebarTab
    ),
    worktreeCardProperties: normalizeWorktreeCardProperties(state.ui?.worktreeCardProperties),
    showAgentModels: state.ui?.showAgentModels !== false,
    agentActivityDisplayMode: normalizeAgentActivityDisplayMode(state.ui?.agentActivityDisplayMode),
    workspaceStatuses: normalizeWorkspaceStatuses(state.ui?.workspaceStatuses),
    workspaceBoardOpacity: clampWorkspaceBoardOpacity(state.ui?.workspaceBoardOpacity),
    workspaceBoardColumnWidth: clampWorkspaceBoardColumnWidth(state.ui?.workspaceBoardColumnWidth),
    sidebarBotsHeight: normalizeSidebarBotsHeight(state.ui?.sidebarBotsHeight) ?? undefined,
    sidebarProjectsFirst: state.ui?.sidebarProjectsFirst === true,
    syncTaskStatusFromWorkspaceBoard: state.ui?.syncTaskStatusFromWorkspaceBoard === true,
    usagePercentageDisplay: normalizeUsagePercentageDisplay(state.ui?.usagePercentageDisplay),
    statusBarUsageMode: normalizeStatusBarUsageMode(state.ui?.statusBarUsageMode),
    statusBarUsageFormat: normalizeStatusBarUsageFormat(state.ui?.statusBarUsageFormat),
    statusBarCompactChangeNoticeDismissed:
      state.ui?.statusBarCompactChangeNoticeDismissed !== false,
    trayMinimizeNoticeShown: state.ui?.trayMinimizeNoticeShown === true,
    osc52ClipboardDefaultOnNoticePending: state.ui?.osc52ClipboardDefaultOnNoticePending === true,
    markdownTocPanelWidth: clampMarkdownTocPanelWidth(state.ui?.markdownTocPanelWidth),
    combinedDiffFileTreeWidth: clampCombinedDiffFileTreeWidth(state.ui?.combinedDiffFileTreeWidth),
    visibleWorkspaceHostIds: normalizeVisibleExecutionHostIds(state.ui?.visibleWorkspaceHostIds),
    agentsVisibleHostIds: normalizeVisibleExecutionHostIds(state.ui?.agentsVisibleHostIds),
    workspaceHostOrder: normalizeExecutionHostOrder(state.ui?.workspaceHostOrder),
    manualRepoOrder: normalizeManualRepoOrder(state.ui?.manualRepoOrder),
    browserDefaultZoomLevel: normalizeBrowserPageZoomLevel(state.ui?.browserDefaultZoomLevel),
    explorerDisplayRootByWorktree: normalizeExplorerDisplayRootByWorktree(
      state.ui?.explorerDisplayRootByWorktree
    ),
    gitGraphFiltersByWorktree: normalizeGitGraphFilters(state.ui?.gitGraphFiltersByWorktree),
    showDotfilesByWorktree: normalizeShowDotfilesByWorktree(state.ui?.showDotfilesByWorktree),
    notificationsMutedByWorktree: normalizeNotificationsMutedByWorktree(
      state.ui?.notificationsMutedByWorktree
    ),
    featureTipsSeenIds: normalizeFeatureTipIds(state.ui?.featureTipsSeenIds),
    contextualToursSeenIds: normalizeContextualTourIds(state.ui?.contextualToursSeenIds),
    featureInteractions: normalizeFeatureInteractions(state.ui?.featureInteractions),
    activeView: activeView
  }
}
