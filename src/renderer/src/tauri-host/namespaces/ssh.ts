import type { SshApi } from '../../../../preload/api/ssh/ssh-api'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

const sshMembers = {
  listTargets: () => hostCall('ssh.listTargets'),
  listRemovedTargetLabels: () => hostCall('ssh.listRemovedTargetLabels'),
  addTarget: (args) => hostCall('ssh.addTarget', args),
  updateTarget: (args) => hostCall('ssh.updateTarget', args),
  removeTarget: (args) => hostCall('ssh.removeTarget', args),
  importConfig: (args) => hostCall('ssh.importConfig', args),
  listConfigHosts: (args) => hostCall('ssh.listConfigHosts', args),
  resolveConfigHost: (args) => hostCall('ssh.resolveConfigHost', args),
  connect: (args) => hostCall('ssh.connect', args),
  disconnect: (args) => hostCall('ssh.disconnect', args),
  getState: (args) => hostCall('ssh.getState', args),
  needsPassphrasePrompt: (args) => hostCall('ssh.needsPassphrasePrompt', args),
  testConnection: (args) => hostCall('ssh.testConnection', args),
  onStateChanged: (callback) => hostSubscribe('host:ssh:state-changed', callback),
  onTargetRemoved: (callback) => hostSubscribe('host:ssh:target-removed', callback),
  addPortForward: (args) => hostCall('ssh.addPortForward', args),
  ensurePortForward: (args) => hostCall('ssh.ensurePortForward', args),
  updatePortForward: (args) => hostCall('ssh.updatePortForward', args),
  removePortForward: (args) => hostCall('ssh.removePortForward', args),
  listPortForwards: (args) => hostCall('ssh.listPortForwards', args),
  listUnrestoredPortForwards: (args) => hostCall('ssh.listUnrestoredPortForwards', args),
  removeSavedPortForward: (args) => hostCall('ssh.removeSavedPortForward', args),
  listDetectedPorts: (args) => hostCall('ssh.listDetectedPorts', args),
  onPortForwardsChanged: (callback) => hostSubscribe('host:ssh:port-forwards-changed', callback),
  onDetectedPortsChanged: (callback) => hostSubscribe('host:ssh:detected-ports-changed', callback),
  browseDir: (args) => hostCall('ssh.browseDir', args),
  onCredentialRequest: (callback) => hostSubscribe('host:ssh:credential-request', callback),
  onCredentialResolved: (callback) => hostSubscribe('host:ssh:credential-resolved', callback),
  submitCredential: (args) => hostCall('ssh.submitCredential', args)
} satisfies Required<SshApi>

const registration: NamespaceRegistration = {
  namespace: 'ssh',
  members: sshMembers
}

export default registration
