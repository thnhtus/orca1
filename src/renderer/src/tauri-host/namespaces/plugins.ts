import type { PluginsApi } from '../../../../preload/api/plugins/plugin-host-api'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'
import { pluginEvents } from '../plugin-events'

type PanelImageResult = { contentType: string; bytes: number[] } | null

const pluginsMembers = {
  list: () => hostCall('plugins.list'),
  listLanguagePacks: () => hostCall('plugins.listLanguagePacks'),
  listThemes: () => hostCall('plugins.listThemes'),
  listTerminalThemes: () => hostCall('plugins.listTerminalThemes'),
  listIconThemes: () => hostCall('plugins.listIconThemes'),
  loadIconTheme: (id) => hostCall('plugins.loadIconTheme', { id }),
  listSyntaxes: () => hostCall('plugins.listSyntaxes'),
  loadSyntax: (id) => hostCall('plugins.loadSyntax', { id }),
  consent: (args) => hostCall('plugins.consent', args),
  setEnabled: (args) => hostCall('plugins.setEnabled', args),
  readPanelEntry: (args) => hostCall('plugins.readPanelEntry', args),
  readCustomEditorEntry: (args) => hostCall('plugins.readCustomEditorEntry', args),
  readNewFileTemplate: (args) => hostCall('plugins.readNewFileTemplate', args),
  invokeCommand: (args) => hostCall('plugins.invokeCommand', args),
  panelAction: (args) => hostCall('plugins.panelAction', args),
  panelState: (args) => hostCall('plugins.panelState', args),
  getSettings: (args) => hostCall('plugins.getSettings', args),
  setSetting: (args) => hostCall('plugins.setSetting', args),
  panelImage: async (args) => {
    const res = await hostCall<PanelImageResult>('plugins.panelImage', args)
    return res ? { contentType: res.contentType, bytes: new Uint8Array(res.bytes) } : null
  },
  resolveGitSource: (args) => hostCall('plugins.resolveGitSource', args),
  install: (source) => hostCall('plugins.install', source),
  listMarketplaces: (args) => hostCall('plugins.listMarketplaces', args),
  addMarketplace: (source) => hostCall('plugins.addMarketplace', source),
  removeMarketplace: (args) => hostCall('plugins.removeMarketplace', args),
  refreshMarketplaces: (args) => hostCall('plugins.refreshMarketplaces', args),
  listMarketplacePlugins: (args) => hostCall('plugins.listMarketplacePlugins', args),
  suggestForFileType: (fileType, purpose) =>
    hostCall('plugins.suggestForFileType', { fileType, purpose }),
  previewMarketplacePlugin: (args) => hostCall('plugins.previewMarketplacePlugin', args),
  installMarketplacePlugin: (preview) => hostCall('plugins.installMarketplacePlugin', preview),
  previewMarketplaceUpdate: (args) => hostCall('plugins.previewMarketplaceUpdate', args),
  rollbackMarketplacePlugin: (args) => hostCall('plugins.rollbackMarketplacePlugin', args),
  getRollbackVersion: (args) => hostCall('plugins.getRollbackVersion', args),
  getInstalledManifest: (args) => hostCall('plugins.getInstalledManifest', args),
  remove: (args) => hostCall('plugins.remove', args),
  getLogs: (args) => hostCall('plugins.getLogs', args),
  refresh: () => hostCall('plugins.refresh'),
  takeRequiredPluginFailures: () => hostCall('plugins.takeRequiredPluginFailures'),
  answerViewRequest: (reply): void => {
    void hostCall('plugins.answerViewRequest', reply).catch(() => {})
  },
  getAutoUpdateState: () => hostCall('plugins.getAutoUpdateState'),
  takeUpdateReviewNotices: () => hostCall('plugins.takeUpdateReviewNotices'),
  getInstallCounts: () => hostCall('plugins.getInstallCounts'),
  statusBarState: () => hostCall('plugins.statusBarState'),
  editorSaveHook: (event) => hostCall('plugins.editorSaveHook', event),
  ...pluginEvents
} satisfies Required<PluginsApi>

const registration: NamespaceRegistration = {
  namespace: 'plugins',
  members: pluginsMembers
}

export default registration
