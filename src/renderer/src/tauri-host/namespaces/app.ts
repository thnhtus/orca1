import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type AppIdentity = PreloadApi['app']['getIdentity'] extends () => Promise<infer T> ? T : never
type MacosUpgradeSupport = PreloadApi['app']['getMacosUpgradeSupport'] extends
  | ((minimumMacosVersion: string) => Promise<infer T>)
  | undefined
  ? T
  : never

const registration: NamespaceRegistration = {
  namespace: 'app',
  members: {
    getIdentity: (): Promise<AppIdentity> => hostCall('app.getIdentity'),
    getMacosUpgradeSupport: (minimumMacosVersion: string): Promise<MacosUpgradeSupport> =>
      hostCall('app.getMacosUpgradeSupport', minimumMacosVersion),
    quit: (): Promise<void> => hostCall('app.quit'),
    relaunch: (): Promise<void> => hostCall('app.relaunch'),
    restart: (): Promise<void> => hostCall('app.restart'),
    reload: (): Promise<void> => hostCall('app.reload')
  },
  // Read-only: identity is derived from env + build profile, no user data touched.
  smoke: async () => {
    const identity = await hostCall<AppIdentity>('app.getIdentity')
    return { identityName: identity.name, identityIsDev: identity.isDev }
  }
}

export default registration
