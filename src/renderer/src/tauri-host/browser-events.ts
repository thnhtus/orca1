import type { BrowserApi } from '../../../preload/api/browser/browser-api'
import { hostSubscribe } from './host-events'

export const browserEvents = {
  onClientPageRendererRequest: (callback) =>
    hostSubscribe<
      Parameters<Parameters<NonNullable<BrowserApi['onClientPageRendererRequest']>>[0]>[0]
    >('host:browser:client-page-renderer-request', (payload) => {
      void callback(payload)
    }),
  onGuestMetadata: (callback) => hostSubscribe('host:browser:guest-metadata', callback),
  onWebAuthnAccountRequest: (callback) =>
    hostSubscribe('host:browser:webauthn-account-request', callback),
  onWebAuthnAccountRequestClosed: (callback) =>
    hostSubscribe('host:browser:webauthn-account-request-closed', callback),
  onPagePromptRequest: (callback) => hostSubscribe('host:browser:page-prompt-request', callback),
  onPagePromptClosed: (callback) => hostSubscribe('host:browser:page-prompt-closed', callback),
  onDevToolsDockChanged: (callback) =>
    hostSubscribe('host:browser:devtools-dock-changed', callback),
  onGuestLoadFailed: (callback) => hostSubscribe('host:browser:guest-load-failed', callback),
  onCertificateFailureChanged: (callback) =>
    hostSubscribe('host:browser:certificate-failure-changed', callback),
  onPermissionDenied: (callback) => hostSubscribe('host:browser:permission-denied', callback),
  onPopup: (callback) => hostSubscribe('host:browser:popup', callback),
  onDownloadRequested: (callback) => hostSubscribe('host:browser:download-requested', callback),
  onDownloadProgress: (callback) => hostSubscribe('host:browser:download-progress', callback),
  onDownloadFinished: (callback) => hostSubscribe('host:browser:download-finished', callback),
  onContextMenuRequested: (callback) =>
    hostSubscribe('host:browser:context-menu-requested', callback),
  onContextMenuDismissed: (callback) =>
    hostSubscribe('host:browser:context-menu-dismissed', callback),
  onTargetUrlChanged: (callback) => hostSubscribe('host:browser:target-url-changed', callback),
  onNavigationUpdate: (callback) => hostSubscribe('host:browser:navigation-update', callback),
  onActivateView: (callback) => hostSubscribe('host:browser:activate-view', callback),
  onCapturePaintHold: (callback) => hostSubscribe('host:browser:capture-paint-hold', callback),
  onPaneFocus: (callback) => hostSubscribe('host:browser:pane-focus', callback),
  onOpenLinkInOrcaTab: (callback) => hostSubscribe('host:browser:open-link-in-orca-tab', callback),
  onGuestEscape: (callback) => hostSubscribe('host:browser:guest-escape', callback),
  onSessionProfilesChanged: (callback) =>
    hostSubscribe('host:browser:session-profiles-changed', callback),
  onExtensionsChanged: (callback) => hostSubscribe('host:browser:extensions-changed', callback),
  onGrabModeToggle: (callback) =>
    hostSubscribe<{
      browserPageId: string
      intent: Parameters<Parameters<BrowserApi['onGrabModeToggle']>[0]>[1]
    }>('host:browser:grab-mode-toggle', (ev) => callback(ev.browserPageId, ev.intent)),
  onGrabPolicyRetired: (callback) => hostSubscribe('host:browser:grab-policy-retired', callback),
  onGrabActionShortcut: (callback) => hostSubscribe('host:browser:grab-action-shortcut', callback),
  onGuestIdleDiscardDue: (callback) =>
    hostSubscribe('host:browser:guest-idle-discard-due', callback),
  onGuestDiscardProtectionChanged: (callback) =>
    hostSubscribe('host:browser:guest-discard-protection-changed', callback),
  onLoadStall: (callback) => hostSubscribe('host:browser:load-stall', callback),
  onExtensionsToolbarChanged: (callback) =>
    hostSubscribe('host:browser:extensions-toolbar-changed', callback),
  onExtensionsPopupRequested: (callback) =>
    hostSubscribe('host:browser:extensions-popup-requested', callback),
  onRequestTabActivate: (callback) => hostSubscribe('host:browser:request-tab-activate', callback),
  onExtensionsSidePanelsChanged: (callback) =>
    hostSubscribe('host:browser:extensions-side-panels-changed', callback),
  onExtensionInstallPrompt: (callback) =>
    hostSubscribe('host:browser:extension-install-prompt', callback),
  onExtensionInstallPromptClosed: (callback) =>
    hostSubscribe('host:browser:extension-install-prompt-closed', callback),
  onAgentInputFocusGuard: (callback) =>
    hostSubscribe('host:browser:agent-input-focus-guard', callback),
  onAgentActivity: (callback) => hostSubscribe('host:browser:agent-activity', callback),
  onAgentCursor: (callback) => hostSubscribe('host:browser:agent-cursor', callback),
  onAgentViewportApplied: (callback) =>
    hostSubscribe('host:browser:agent-viewport-applied', callback),
  onRemoteHostControlNotice: (callback) =>
    hostSubscribe('host:browser:remote-host-control-notice', callback),
  onAudioStateChanged: (callback) => hostSubscribe('host:browser:audio-state-changed', callback),
  onAudioMutedChanged: (callback) => hostSubscribe('host:browser:audio-muted-changed', callback)
} satisfies Pick<
  Required<BrowserApi>,
  | 'onClientPageRendererRequest'
  | 'onGuestMetadata'
  | 'onWebAuthnAccountRequest'
  | 'onWebAuthnAccountRequestClosed'
  | 'onPagePromptRequest'
  | 'onPagePromptClosed'
  | 'onDevToolsDockChanged'
  | 'onGuestLoadFailed'
  | 'onCertificateFailureChanged'
  | 'onPermissionDenied'
  | 'onPopup'
  | 'onDownloadRequested'
  | 'onDownloadProgress'
  | 'onDownloadFinished'
  | 'onContextMenuRequested'
  | 'onContextMenuDismissed'
  | 'onTargetUrlChanged'
  | 'onNavigationUpdate'
  | 'onActivateView'
  | 'onCapturePaintHold'
  | 'onPaneFocus'
  | 'onOpenLinkInOrcaTab'
  | 'onGuestEscape'
  | 'onSessionProfilesChanged'
  | 'onExtensionsChanged'
  | 'onGrabModeToggle'
  | 'onGrabPolicyRetired'
  | 'onGrabActionShortcut'
  | 'onGuestIdleDiscardDue'
  | 'onGuestDiscardProtectionChanged'
  | 'onLoadStall'
  | 'onExtensionsToolbarChanged'
  | 'onExtensionsPopupRequested'
  | 'onRequestTabActivate'
  | 'onExtensionsSidePanelsChanged'
  | 'onExtensionInstallPrompt'
  | 'onExtensionInstallPromptClosed'
  | 'onAgentInputFocusGuard'
  | 'onAgentActivity'
  | 'onAgentCursor'
  | 'onAgentViewportApplied'
  | 'onRemoteHostControlNotice'
  | 'onAudioStateChanged'
  | 'onAudioMutedChanged'
>
