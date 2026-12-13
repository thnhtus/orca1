import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type RuntimeNsApi = PreloadApi['runtime']

const runtimeMembers = {
  syncAgentStatus: (batch) => hostCall('runtime.syncAgentStatus', batch),
  syncWindowGraph: (graph) => hostCall('runtime.syncWindowGraph', graph),
  getStatus: () => hostCall('runtime.getStatus'),
  call: (args) => hostCall('runtime.call', args),
  subscribe: async (args, callback) => {
    const { subscriptionId } = await hostCall<{ subscriptionId: string }>('runtime.subscribe', args)
    const unlisten = hostSubscribe<Parameters<typeof callback>[0]>(
      `host:runtime:sub:${subscriptionId}`,
      callback
    )
    return {
      unsubscribe: () => {
        unlisten()
        void hostCall('runtime.unsubscribe', { subscriptionId }).catch(() => {})
      },
      sendBinary: () => {}
    }
  },
  getTerminalFitOverrides: () => hostCall('runtime.getTerminalFitOverrides'),
  getTerminalDrivers: () => hostCall('runtime.getTerminalDrivers'),
  getBrowserDrivers: () => hostCall('runtime.getBrowserDrivers'),
  getBrowserRemoteViewerPages: () => hostCall('runtime.getBrowserRemoteViewerPages'),
  getClientHostedBrowserRows: () => hostCall('runtime.getClientHostedBrowserRows'),
  restoreTerminalFit: (ptyId) => hostCall('runtime.restoreTerminalFit', { ptyId }),
  reclaimBrowserForDesktop: (browserPageId) =>
    hostCall('runtime.reclaimBrowserForDesktop', { browserPageId }),
  onTerminalFitOverrideChanged: (callback) =>
    hostSubscribe('host:runtime:terminal-fit-override-changed', callback),
  onTerminalDriverChanged: (callback) =>
    hostSubscribe('host:runtime:terminal-driver-changed', callback),
  onNativeChatLaunchDraftResolved: (callback) =>
    hostSubscribe('host:runtime:native-chat-launch-draft-resolved', callback),
  onBrowserDriverChanged: (callback) =>
    hostSubscribe('host:runtime:browser-driver-changed', callback),
  onBrowserRemoteViewersChanged: (callback) =>
    hostSubscribe('host:runtime:browser-remote-viewers-changed', callback),
  onClientHostedBrowserRowsChanged: (callback) =>
    hostSubscribe('host:runtime:client-hosted-browser-rows-changed', callback),
  onSidebarInputsChanged: (callback) =>
    hostSubscribe('host:runtime:sidebar-inputs-changed', callback),
  onOrchestrationSessionWorkersChanged: (callback) =>
    hostSubscribe('host:runtime:orchestration-session-workers-changed', callback),
  onPeerMailReturned: (callback) => hostSubscribe('host:runtime:peer-mail-returned', callback),
  onMcpServersChanged: (callback) => hostSubscribe('host:runtime:mcp-servers-changed', callback)
} satisfies Required<RuntimeNsApi>

const registration: NamespaceRegistration = {
  namespace: 'runtime',
  members: runtimeMembers
}

export default registration
