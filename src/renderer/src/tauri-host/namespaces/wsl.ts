import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'wsl',
  members: {
    isAvailable: (): Promise<boolean> => hostCall<boolean>('wsl.isAvailable'),
    listDistros: (): Promise<string[]> => hostCall<string[]>('wsl.listDistros'),
    resolveMappedDrivePath: (path: string): Promise<string | null> =>
      hostCall<string | null>('wsl.resolveMappedDrivePath', { path })
  },
  smoke: async () => {
    const [available, distros] = await Promise.all([
      hostCall<boolean>('wsl.isAvailable'),
      hostCall<string[]>('wsl.listDistros')
    ])
    return { wslAvailable: available, wslDistroCount: distros.length }
  }
}

export default registration
