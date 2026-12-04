import type { PreloadApi } from '../../../preload/api-types'
import type { BrowserFindSource } from '../../../shared/browser/guest-lifecycle/browser-find-source'
import { hostSubscribe } from './host-events'

type UiApi = PreloadApi['ui']

export async function blobToBase64(blob: Blob): Promise<string> {
  const bytes = new Uint8Array(await blob.arrayBuffer())
  const chunks: string[] = []
  const chunkSize = 0x8000
  for (let i = 0; i < bytes.length; i += chunkSize) {
    chunks.push(String.fromCharCode(...bytes.subarray(i, i + chunkSize)))
  }
  return btoa(chunks.join(''))
}

export const uiCommandEventSubscriptions = {
  onStateChanged: (listener) => hostSubscribe('ui:stateChanged', listener),
  onOpenSettings: (callback) => hostSubscribe('ui:openSettings', callback),
  onQuitAndStopAllSessions: (callback) => hostSubscribe('ui:quitAndStopAllSessions', callback),
  onOpenSkillShare: (callback) => hostSubscribe('ui:openSkillShare', callback),
  onBotLinkPending: (callback) => hostSubscribe('ui:botLinkPending', callback),
  onOpenPluginInstallLink: (callback) => hostSubscribe('ui:openPluginInstallLink', callback),
  onOpenMarkdownFiles: (callback) => hostSubscribe('ui:openMarkdownFiles', callback),
  onOpenSetupGuide: (callback) => hostSubscribe('ui:openSetupGuide', callback),
  onOpenFeatureTour: (callback) => hostSubscribe('ui:openFeatureTour', callback),
  onOpenCrashReport: (callback) => hostSubscribe('ui:openCrashReport', callback),
  onToggleLeftSidebar: (callback) => hostSubscribe('ui:toggleLeftSidebar', callback),
  onToggleRightSidebar: (callback) => hostSubscribe('ui:toggleRightSidebar', callback),
  onToggleWorktreePalette: (callback) => hostSubscribe('ui:toggleWorktreePalette', callback),
  onToggleFloatingTerminal: (callback) => hostSubscribe('ui:toggleFloatingTerminal', callback),
  onTerminalShortcutCaptured: (callback) => hostSubscribe('ui:terminalShortcutCaptured', callback),
  onOpenQuickOpen: (callback) => hostSubscribe('ui:openQuickOpen', callback),
  onToggleQuickCommandsMenu: (callback) => hostSubscribe('ui:toggleQuickCommandsMenu', callback),
  onOpenNewWorkspace: (callback) => hostSubscribe('ui:openNewWorkspace', callback),
  onOpenWorkspaceBoard: (callback) => hostSubscribe('ui:openWorkspaceBoard', callback),
  onOpenTasks: (callback) => hostSubscribe('ui:openTasks', callback),
  onToggleAgentDashboard: (callback) => hostSubscribe('ui:toggleAgentDashboard', callback),
  onJumpToWorktreeIndex: (callback) => hostSubscribe('ui:jumpToWorktreeIndex', callback),
  onJumpToTabIndex: (callback) => hostSubscribe('ui:jumpToTabIndex', callback),
  onWorktreeHistoryNavigate: (callback) => hostSubscribe('ui:worktreeHistoryNavigate', callback),
  onToggleProjectsCollapse: (callback) => hostSubscribe('ui:toggleProjectsCollapse', callback),
  onCloseActiveTab: (callback) => hostSubscribe('ui:closeActiveTab', callback),
  onCloseFloatingItem: (callback) => hostSubscribe('ui:closeFloatingItem', callback),
  onSelectFloatingIndex: (callback) => hostSubscribe('ui:selectFloatingIndex', callback),
  onSwitchRecentTab: (callback) => hostSubscribe('ui:switchRecentTab', callback),
  onCtrlTabKeyDown: (callback) => hostSubscribe('ui:ctrlTabKeyDown', callback),
  onCtrlTabKeyUp: (callback) => hostSubscribe('ui:ctrlTabKeyUp', callback),
  onToggleStatusBar: (callback) => hostSubscribe('ui:toggleStatusBar', callback),
  onDictationKeyDown: (callback) => hostSubscribe('ui:dictationKeyDown', callback),
  onExportPdfRequested: (callback) => hostSubscribe('ui:exportPdfRequested', callback),
  onAppMenuPaste: (callback) => hostSubscribe('ui:appMenuPaste', callback),
  onAppMenuSelectionAction: (callback) => hostSubscribe('ui:appMenuSelectionAction', callback),
  onEditableContextPaste: (callback) => hostSubscribe('ui:editableContextPaste', callback),
  onRequestTabCreate: (callback) => hostSubscribe('ui:requestTabCreate', callback),
  onRequestRemoteCliBrowserScope: (callback) =>
    hostSubscribe('ui:requestRemoteCliBrowserScope', callback),
  onRequestTabSetProfile: (callback) => hostSubscribe('ui:requestTabSetProfile', callback),
  onRequestTabClose: (callback) => hostSubscribe('ui:requestTabClose', callback),
  onBrowserPageTabShortcut: (callback) => hostSubscribe('ui:browserPageTabShortcut', callback),
  onFocusBrowserAddressBar: (callback) => hostSubscribe('ui:focusBrowserAddressBar', callback),
  onShowBrowserHistory: (callback) => hostSubscribe('ui:showBrowserHistory', callback),
  onFindInBrowserPage: (source, callback) =>
    hostSubscribe<{ source?: BrowserFindSource } | undefined>('ui:findInBrowserPage', (payload) => {
      if (!payload?.source || payload.source === source) {
        callback()
      }
    }),
  onReloadBrowserPage: (callback) => hostSubscribe('ui:reloadBrowserPage', callback),
  onBrowserHistoryNavigate: (callback) => hostSubscribe('ui:browserHistoryNavigate', callback),
  onBrowserPagePointerDown: (callback) => hostSubscribe('ui:browserPagePointerDown', callback),
  onZoomBrowserPage: (callback) => hostSubscribe('ui:zoomBrowserPage', callback),
  onScrollBrowserPage: (callback) => hostSubscribe('ui:scrollBrowserPage', callback),
  onHardReloadBrowserPage: (callback) => hostSubscribe('ui:hardReloadBrowserPage', callback),
  onActivateWorktree: (callback) => hostSubscribe('ui:activateWorktree', callback),
  onCreateTerminal: (callback) => hostSubscribe('ui:createTerminal', callback),
  onRequestTerminalCreate: (callback) => hostSubscribe('ui:requestTerminalCreate', callback),
  onRequestTerminalTabMount: (callback) => hostSubscribe('ui:requestTerminalTabMount', callback),
  onPublishAgentLaunchTab: (callback) => hostSubscribe('ui:publishAgentLaunchTab', callback),
  onAgentLaunchPaneVerdict: (callback) => hostSubscribe('ui:agentLaunchPaneVerdict', callback),
  onLaunchRecipe: (callback) => hostSubscribe('ui:launchRecipe', callback),
  onRevealTerminalPane: (callback) => hostSubscribe('ui:revealTerminalPane', callback),
  onApplyAgentPaneActivity: (callback) => hostSubscribe('ui:applyAgentPaneActivity', callback),
  onSplitTerminal: (callback) => hostSubscribe('ui:splitTerminal', callback),
  onRenameTerminal: (callback) => hostSubscribe('ui:renameTerminal', callback),
  onSetPaneTitle: (callback) => hostSubscribe('ui:setPaneTitle', callback),
  onFocusTerminal: (callback) => hostSubscribe('ui:focusTerminal', callback),
  onFocusEditorTab: (callback) => hostSubscribe('ui:focusEditorTab', callback),
  onCloseSessionTab: (callback) => hostSubscribe('ui:closeSessionTab', callback),
  onSessionTabCloseRequest: (callback) => hostSubscribe('ui:sessionTabCloseRequest', callback),
  onMoveSessionTab: (callback) => hostSubscribe('ui:moveSessionTab', callback),
  onTerminalPaneMoveToNewTabRequest: (callback) =>
    hostSubscribe('ui:terminalPaneMoveToNewTabRequest', callback),
  onOpenFileFromMobile: (callback) => hostSubscribe('ui:openFileFromMobile', callback),
  onRevealEditorTabFromRuntime: (callback) =>
    hostSubscribe('ui:revealEditorTabFromRuntime', callback),
  onOpenDiffFromMobile: (callback) => hostSubscribe('ui:openDiffFromMobile', callback),
  onCloseTerminal: (callback) => hostSubscribe('ui:closeTerminal', callback),
  onTerminalTabCloseRequest: (callback) => hostSubscribe('ui:terminalTabCloseRequest', callback),
  onWorkspaceSleep: (callback) => hostSubscribe('ui:workspaceSleep', callback),
  onProjectMovePause: (callback) => hostSubscribe('ui:projectMovePause', callback),
  onTerminalZoom: (callback) => hostSubscribe('ui:terminalZoom', callback),
  onSystemResumed: (callback) => hostSubscribe('ui:systemResumed', callback),
  onSleepingMailChanged: (callback) => hostSubscribe('ui:sleepingMailChanged', callback),
  onResumeSleepingAgents: (callback) => hostSubscribe('ui:resumeSleepingAgents', callback),
  onAgentSessionUploadRemoved: (callback) =>
    hostSubscribe('ui:agentSessionUploadRemoved', callback),
  onRichMarkdownContextCommand: (callback) =>
    hostSubscribe('ui:richMarkdownContextCommand', callback),
  onFullscreenChanged: (callback) => hostSubscribe('ui:fullscreenChanged', callback),
  onMaximizeChanged: (callback) => hostSubscribe('ui:maximizeChanged', callback),
  onWindowActiveChanged: (callback) => hostSubscribe('ui:windowActiveChanged', callback),
  onWindowCloseRequested: (callback) => hostSubscribe('ui:windowCloseRequested', callback)
} satisfies Partial<UiApi>
