import type { BrowserApi } from '../../../../preload/api/browser/browser-api'
import { browserEvents } from '../browser-events'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const browserMembers = {
  readClientHostId: () => 'tauri-desktop',
  getGuestMetadata: (args) => hostCall('browser.getGuestMetadata', args),
  registerGuest: (args) => hostCall('browser.registerGuest', args),
  isGuestRegistered: (args) => hostCall('browser.isGuestRegistered', args),
  repairGuestRegistration: (args) => hostCall('browser.repairGuestRegistration', args),
  unregisterGuest: (args) => hostCall('browser.unregisterGuest', args),
  respondWebAuthnAccount: (response) => hostCall('browser.respondWebAuthnAccount', response),
  respondPagePrompt: (response) => hostCall('browser.respondPagePrompt', response),
  openStreamedExternalAppLink: (url) => hostCall('browser.openStreamedExternalAppLink', { url }),
  openDevTools: (args) => hostCall('browser.openDevTools', args),
  closeDevTools: (args) => hostCall('browser.closeDevTools', args),
  setDevToolsDockBounds: (args) => hostCall('browser.setDevToolsDockBounds', args),
  addWordToDictionary: (args) => hostCall('browser.addWordToDictionary', args),
  copyImageAt: (args) => hostCall('browser.copyImageAt', args),
  insertDictationText: (args) => hostCall('browser.insertDictationText', args),
  setViewportOverride: (args) => hostCall('browser.setViewportOverride', args),
  getPageSiteDisplay: (args) => hostCall('browser.getPageSiteDisplay', args),
  zoomPage: (args) => hostCall('browser.zoomPage', args),
  setPageSiteColorScheme: (args) => hostCall('browser.setPageSiteColorScheme', args),
  reportViewportScrollState: (args): void => {
    void hostCall('browser.reportViewportScrollState', args).catch(() => {})
  },
  setAnnotationViewportBridge: (args) => hostCall('browser.setAnnotationViewportBridge', args),
  publishClientPageMetadata: (args) => hostCall('browser.publishClientPageMetadata', args),
  proceedCertificate: (args) => hostCall('browser.proceedCertificate', args),
  cancelDownload: (args) => hostCall('browser.cancelDownload', args),
  copyServerDownload: (args) => hostCall('browser.copyServerDownload', args),
  cancelServerDownloadCopy: (args) => hostCall('browser.cancelServerDownloadCopy', args),
  sessionListProfiles: () => hostCall('browser.sessionListProfiles'),
  prepareSshWorkspacePartition: (args) => hostCall('browser.prepareSshWorkspacePartition', args),
  sessionCreateProfile: (args) => hostCall('browser.sessionCreateProfile', args),
  sessionEnsureManagedProfile: (args) => hostCall('browser.sessionEnsureManagedProfile', args),
  identityGet: () => hostCall('browser.identityGet'),
  identitySet: (mode) => hostCall('browser.identitySet', { mode }),
  sessionDeleteProfile: (args) => hostCall('browser.sessionDeleteProfile', args),
  sessionImportCookies: (args) => hostCall('browser.sessionImportCookies', args),
  sessionDetectBrowsers: () => hostCall('browser.sessionDetectBrowsers'),
  sessionDetectBrowsersForClientHost: (args) =>
    hostCall('browser.sessionDetectBrowsersForClientHost', args),
  sessionImportFromBrowser: (args) => hostCall('browser.sessionImportFromBrowser', args),
  sessionImportFromBrowserForClientHost: (args) =>
    hostCall('browser.sessionImportFromBrowserForClientHost', args),
  sessionClientRouteImportSources: (args) =>
    hostCall('browser.sessionClientRouteImportSources', args),
  sitePermissionsList: (args) => hostCall('browser.sitePermissionsList', args),
  sitePermissionsSet: (args) => hostCall('browser.sitePermissionsSet', args),
  notifyActiveTabChanged: (args) => hostCall('browser.notifyActiveTabChanged', args),
  extensionsList: (args) => hostCall('browser.extensionsList', args),
  extensionsSetEnabled: (args) => hostCall('browser.extensionsSetEnabled', args),
  extensionsRemove: (args) => hostCall('browser.extensionsRemove', args),
  extensionsLoadUnpacked: (args) => hostCall('browser.extensionsLoadUnpacked', args),
  extensionsReload: (args) => hostCall('browser.extensionsReload', args),
  extensionsOpenOptions: (args) => hostCall('browser.extensionsOpenOptions', args),
  extensionsReviewUpdate: (args) => hostCall('browser.extensionsReviewUpdate', args),
  setGrabMode: (args) => hostCall('browser.setGrabMode', args),
  awaitGrabSelection: (args) => hostCall('browser.awaitGrabSelection', args),
  cancelGrab: (args) => hostCall('browser.cancelGrab', args),
  setGrabLabelAvoidArea: (args) => hostCall('browser.setGrabLabelAvoidArea', args),
  grabPickedElementPresent: (args) => hostCall('browser.grabPickedElementPresent', args),
  captureSelectionScreenshot: (args) => hostCall('browser.captureSelectionScreenshot', args),
  extractHoverPayload: (args) => hostCall('browser.extractHoverPayload', args),
  captureCleanPage: (args) => hostCall('browser.captureCleanPage', args),
  reportGuestVisibility: (report): void => {
    void hostCall('browser.reportGuestVisibility', report).catch(() => {})
  },
  refuseGuestIdleDiscard: (request): void => {
    void hostCall('browser.refuseGuestIdleDiscard', request).catch(() => {})
  },
  preparePageAttach: (args) => hostCall('browser.preparePageAttach', args),
  reserveGuestDiscard: (args): boolean => {
    void hostCall('browser.reserveGuestDiscard', args).catch(() => {})
    return true
  },
  wakeClientPage: (args) => hostCall('browser.wakeClientPage', args),
  acknowledgeGuestRemoval: (args) => hostCall('browser.acknowledgeGuestRemoval', args),
  getGuestDiscardProtection: (args) => hostCall('browser.getGuestDiscardProtection', args),
  extensionsToolbarState: (args) => hostCall('browser.extensionsToolbarState', args),
  extensionsSetPinned: (args) => hostCall('browser.extensionsSetPinned', args),
  extensionsActivateAction: (args) => hostCall('browser.extensionsActivateAction', args),
  extensionsPageIcon: (args) => hostCall('browser.extensionsPageIcon', args),
  replyTabActivate: (reply): void => {
    void hostCall('browser.replyTabActivate', reply).catch(() => {})
  },
  extensionsSidePanels: () => hostCall('browser.extensionsSidePanels'),
  extensionsSidePanelAttach: (args) => hostCall('browser.extensionsSidePanelAttach', args),
  extensionsSidePanelClose: (args) => hostCall('browser.extensionsSidePanelClose', args),
  extensionsSidePanelShown: (args) => hostCall('browser.extensionsSidePanelShown', args),
  extensionsInstallFromWebStore: (args) => hostCall('browser.extensionsInstallFromWebStore', args),
  respondExtensionInstallPrompt: (response) =>
    hostCall('browser.respondExtensionInstallPrompt', response),
  extensionsContextMenuClick: (args) => hostCall('browser.extensionsContextMenuClick', args),
  extensionsActionContextMenu: (args) => hostCall('browser.extensionsActionContextMenu', args),
  sessionImportCookiesForClientHost: (args) =>
    hostCall('browser.sessionImportCookiesForClientHost', args),
  sessionResolvePartition: (args) => hostCall('browser.sessionResolvePartition', args),
  sessionGoogleCookieClearTarget: (args) =>
    hostCall('browser.sessionGoogleCookieClearTarget', args),
  sessionClearGoogleCookies: (target) => hostCall('browser.sessionClearGoogleCookies', target),
  sessionClearCookies: (args) => hostCall('browser.sessionClearCookies', args),
  sessionClearCookiesForClientHost: (args) =>
    hostCall('browser.sessionClearCookiesForClientHost', args),
  sessionClearCookiesForSshHost: (args) => hostCall('browser.sessionClearCookiesForSshHost', args),
  agentInputFocusGuardReady: (token, composing): void => {
    void hostCall('browser.agentInputFocusGuardReady', { token, composing }).catch(() => {})
  },
  agentCursorArrived: (sequence): void => {
    void hostCall('browser.agentCursorArrived', { sequence }).catch(() => {})
  },
  stopRemoteHostControl: (targetId) => hostCall('browser.stopRemoteHostControl', { targetId }),
  disallowRemoteHostControl: (targetId) =>
    hostCall('browser.disallowRemoteHostControl', { targetId }),
  setPageAudioMuted: (args) => hostCall('browser.setPageAudioMuted', args),
  ...browserEvents
} satisfies Required<BrowserApi>

const registration: NamespaceRegistration = {
  namespace: 'browser',
  members: browserMembers
}

export default registration
