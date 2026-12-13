import type { PreloadApi } from '../../../preload/api-types'
import { hostSubscribe } from './host-events'

type RuntimeEnvApi = PreloadApi['runtimeEnvironments']
type WslHostsApi = NonNullable<RuntimeEnvApi['wslHosts']>
type PortForwardsApi = NonNullable<RuntimeEnvApi['portForwards']>

export const runtimeEnvEvents = {
  onStatusChanged: (callback) =>
    hostSubscribe('host:runtime-environments:status-changed', callback),
  onCatalogChanged: (callback) =>
    hostSubscribe('host:runtime-environments:catalog-changed', callback),
  onSharedControlDiagnostics: (callback) =>
    hostSubscribe('host:runtime-environments:shared-control-diagnostics', callback),
  onWslAccountNotApplied: (callback) =>
    hostSubscribe('host:runtime-environments:wsl-account-not-applied', callback)
} satisfies Pick<
  Required<RuntimeEnvApi>,
  'onStatusChanged' | 'onCatalogChanged' | 'onSharedControlDiagnostics' | 'onWslAccountNotApplied'
>

export const portForwardsOnChanged: PortForwardsApi['onChanged'] = (callback) =>
  hostSubscribe('host:runtime-environments:port-forwards-changed', callback)

export const wslHostEvents = {
  onCapabilityChanged: (callback) => hostSubscribe('host:wsl-hosts:capability-changed', callback),
  onAddProgress: (callback) => hostSubscribe('host:wsl-hosts:add-progress', callback),
  onStatusChanged: (callback) => hostSubscribe('host:wsl-hosts:status-changed', callback)
} satisfies Pick<Required<WslHostsApi>, 'onCapabilityChanged' | 'onAddProgress' | 'onStatusChanged'>
