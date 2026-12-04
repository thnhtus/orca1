import type { PreloadApi } from '../../../../preload/api-types'
import type { ManagedOrcadPreloadApi } from '../../../../preload/api/runtime/managed-orcad-api'
import type { RuntimePortForwardsPreloadApi } from '../../../../preload/api/runtime/runtime-port-forwards-api'
import type { WslHostsPreloadApi } from '../../../../preload/api/wsl/wsl-hosts-api'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'
import {
  portForwardsOnChanged,
  runtimeEnvEvents,
  wslHostEvents
} from '../runtime-environment-events'

type RuntimeEnvApi = PreloadApi['runtimeEnvironments']

const managedOrcad = {
  deploy: (args) => hostCall('runtimeEnvironments.managedOrcadDeploy', args),
  getStatus: (args) => hostCall('runtimeEnvironments.managedOrcadGetStatus', args),
  update: (args) => hostCall('runtimeEnvironments.managedOrcadUpdate', args),
  rollback: (args) => hostCall('runtimeEnvironments.managedOrcadRollback', args),
  recover: (args) => hostCall('runtimeEnvironments.managedOrcadRecover', args),
  restart: (args) => hostCall('runtimeEnvironments.managedOrcadRestart', args),
  reclaimStaleLock: (args) => hostCall('runtimeEnvironments.managedOrcadReclaimStaleLock', args),
  stop: (args) => hostCall('runtimeEnvironments.managedOrcadStop', args),
  cancelStop: (args) => hostCall('runtimeEnvironments.managedOrcadCancelStop', args),
  forget: (args) => hostCall('runtimeEnvironments.managedOrcadForget', args),
  linkSshAccess: (args) => hostCall('runtimeEnvironments.managedOrcadLinkSshAccess', args),
  unlinkSshAccess: (args) => hostCall('runtimeEnvironments.managedOrcadUnlinkSshAccess', args),
  convertSshHost: (args) => hostCall('runtimeEnvironments.managedOrcadConvertSshHost', args),
  listPendingMigrations: () => hostCall('runtimeEnvironments.managedOrcadListPendingMigrations'),
  previewDeltaMove: (args) => hostCall('runtimeEnvironments.managedOrcadPreviewDeltaMove', args),
  moveDelta: (args) => hostCall('runtimeEnvironments.managedOrcadMoveDelta', args),
  keepServerVersion: (args) => hostCall('runtimeEnvironments.managedOrcadKeepServerVersion', args),
  allowMoveLeavingBehind: (args) =>
    hostCall('runtimeEnvironments.managedOrcadAllowMoveLeavingBehind', args)
} satisfies Required<ManagedOrcadPreloadApi>

const portForwards = {
  list: () => hostCall('runtimeEnvironments.portForwardsList'),
  add: (args) => hostCall('runtimeEnvironments.portForwardsAdd', args),
  update: (args) => hostCall('runtimeEnvironments.portForwardsUpdate', args),
  remove: (args) => hostCall('runtimeEnvironments.portForwardsRemove', args),
  ensure: (args) => hostCall('runtimeEnvironments.portForwardsEnsure', args),
  takeRestoredMoves: () => hostCall('runtimeEnvironments.portForwardsTakeRestoredMoves'),
  onChanged: portForwardsOnChanged
} satisfies Required<RuntimePortForwardsPreloadApi>

const wslHosts = {
  getCapability: () => hostCall('runtimeEnvironments.wslHostsGetCapability'),
  onCapabilityChanged: wslHostEvents.onCapabilityChanged,
  listDistros: () => hostCall('runtimeEnvironments.wslHostsListDistros'),
  add: (args) => hostCall('runtimeEnvironments.wslHostsAdd', args),
  onAddProgress: wslHostEvents.onAddProgress,
  remove: (args) => hostCall('runtimeEnvironments.wslHostsRemove', args),
  connect: (args) => hostCall('runtimeEnvironments.wslHostsConnect', args),
  getStatuses: () => hostCall('runtimeEnvironments.wslHostsGetStatuses'),
  onStatusChanged: wslHostEvents.onStatusChanged,
  setVisibleWork: (args) => hostCall('runtimeEnvironments.wslHostsSetVisibleWork', args),
  focusHost: (args) => hostCall('runtimeEnvironments.wslHostsFocusHost', args)
} satisfies Required<WslHostsPreloadApi>

const runtimeEnvironmentMembers = {
  desktopCreatedChatIds: () => hostCall('runtimeEnvironments.desktopCreatedChatIds'),
  getStatusSnapshots: () => hostCall('runtimeEnvironments.getStatusSnapshots'),
  ...runtimeEnvEvents,
  list: () => hostCall('runtimeEnvironments.list'),
  addFromPairingCode: (args) => hostCall('runtimeEnvironments.addFromPairingCode', args),
  verifyAndAddFromPairingCode: (args) =>
    hostCall('runtimeEnvironments.verifyAndAddFromPairingCode', args),
  repairFromPairingCode: (args) => hostCall('runtimeEnvironments.repairFromPairingCode', args),
  resolve: (args) => hostCall('runtimeEnvironments.resolve', args),
  remove: (args) => hostCall('runtimeEnvironments.remove', args),
  disconnect: (args) => hostCall('runtimeEnvironments.disconnect', args),
  connect: (args) => hostCall('runtimeEnvironments.connect', args),
  getStatus: (args) => hostCall('runtimeEnvironments.getStatus', args),
  prepareBrowserClientHostPlacement: (args) =>
    hostCall('runtimeEnvironments.prepareBrowserClientHostPlacement', args),
  retryConnectionsNow: () => hostCall('runtimeEnvironments.retryConnectionsNow'),
  call: (args) => hostCall('runtimeEnvironments.call', args),
  subscribeCrewAttempt: async (args, callbacks) => {
    const unlisten = hostSubscribe<Parameters<typeof callbacks.onResponse>[0]>(
      `host:runtime-environments:sub:${args.subscriptionId}`,
      callbacks.onResponse
    )
    const result = await hostCall<
      Awaited<ReturnType<NonNullable<RuntimeEnvApi['subscribeCrewAttempt']>>>
    >('runtimeEnvironments.subscribeCrewAttempt', args)
    if (!result.ok) {
      unlisten()
    }
    return result
  },
  cancelSubscription: (args) => hostCall('runtimeEnvironments.cancelSubscription', args),
  subscribe: async (args, callbacks) => {
    const { subscriptionId } = await hostCall<{ subscriptionId: string }>(
      'runtimeEnvironments.subscribe',
      args
    )
    const unlisten = hostSubscribe<Parameters<typeof callbacks.onResponse>[0]>(
      `host:runtime-environments:sub:${subscriptionId}`,
      callbacks.onResponse
    )
    return {
      unsubscribe: () => {
        unlisten()
        void hostCall('runtimeEnvironments.cancelSubscription', { subscriptionId }).catch(() => {})
        callbacks.onClose?.()
      },
      sendBinary: () => {}
    }
  },
  managedOrcad,
  portForwards,
  wslHosts
} satisfies Required<RuntimeEnvApi>

const registration: NamespaceRegistration = {
  namespace: 'runtimeEnvironments',
  members: runtimeEnvironmentMembers
}

export default registration
