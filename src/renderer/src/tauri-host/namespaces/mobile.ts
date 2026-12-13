import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type MobileApi = PreloadApi['mobile']

const registration: NamespaceRegistration = {
  namespace: 'mobile',
  members: {
    listNetworkInterfaces: () =>
      hostCall<Awaited<ReturnType<MobileApi['listNetworkInterfaces']>>>(
        'mobile.listNetworkInterfaces'
      ),
    getPairingQR: (args?: Parameters<MobileApi['getPairingQR']>[0]) =>
      hostCall<Awaited<ReturnType<MobileApi['getPairingQR']>>>('mobile.getPairingQR', args ?? {}),
    getWindowsFirewallStatus: (args?: Parameters<MobileApi['getWindowsFirewallStatus']>[0]) =>
      hostCall<Awaited<ReturnType<MobileApi['getWindowsFirewallStatus']>>>(
        'mobile.getWindowsFirewallStatus',
        args ?? {}
      ),
    repairWindowsFirewall: () =>
      hostCall<Awaited<ReturnType<MobileApi['repairWindowsFirewall']>>>(
        'mobile.repairWindowsFirewall'
      ),
    openWindowsNetworkSettings: () =>
      hostCall<Awaited<ReturnType<MobileApi['openWindowsNetworkSettings']>>>(
        'mobile.openWindowsNetworkSettings'
      ),
    getRuntimePairingUrl: (args?: Parameters<MobileApi['getRuntimePairingUrl']>[0]) =>
      hostCall<Awaited<ReturnType<MobileApi['getRuntimePairingUrl']>>>(
        'mobile.getRuntimePairingUrl',
        args ?? {}
      ),
    listDevices: () =>
      hostCall<Awaited<ReturnType<MobileApi['listDevices']>>>('mobile.listDevices'),
    revokeDevice: (args: Parameters<MobileApi['revokeDevice']>[0]) =>
      hostCall<Awaited<ReturnType<MobileApi['revokeDevice']>>>('mobile.revokeDevice', args),
    listRuntimeAccessGrants: () =>
      hostCall<Awaited<ReturnType<MobileApi['listRuntimeAccessGrants']>>>(
        'mobile.listRuntimeAccessGrants'
      ),
    revokeRuntimeAccess: (args: Parameters<MobileApi['revokeRuntimeAccess']>[0]) =>
      hostCall<Awaited<ReturnType<MobileApi['revokeRuntimeAccess']>>>(
        'mobile.revokeRuntimeAccess',
        args
      ),
    getRelayStatus: () =>
      hostCall<Awaited<ReturnType<MobileApi['getRelayStatus']>>>('mobile.getRelayStatus'),
    onRelayStatusChanged: (
      callback: Parameters<MobileApi['onRelayStatusChanged']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<MobileApi['onRelayStatusChanged']>[0]>[0]>(
        'mobile:relayStatusChanged',
        callback
      ),
    onDevicesChanged: (callback: Parameters<MobileApi['onDevicesChanged']>[0]): (() => void) =>
      hostSubscribe<void>('mobile:devicesChanged', callback),
    consumePendingUnpairedDeviceAuthFailure: () =>
      hostCall<
        Awaited<ReturnType<NonNullable<MobileApi['consumePendingUnpairedDeviceAuthFailure']>>>
      >('mobile.consumePendingUnpairedDeviceAuthFailure'),
    onUnpairedDeviceAuthFailure: (
      callback: Parameters<NonNullable<MobileApi['onUnpairedDeviceAuthFailure']>>[0]
    ): (() => void) => hostSubscribe<void>('mobile:unpairedDeviceAuthFailure', callback)
  }
}

export default registration
