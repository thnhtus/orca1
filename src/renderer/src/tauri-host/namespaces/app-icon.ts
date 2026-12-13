import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type AppIconApi = PreloadApi['appIcon']

const registration: NamespaceRegistration = {
  namespace: 'appIcon',
  members: {
    importCustom: (): ReturnType<AppIconApi['importCustom']> =>
      hostCall<Awaited<ReturnType<AppIconApi['importCustom']>>>('appIcon.importCustom'),
    readCustomPreview: (): ReturnType<AppIconApi['readCustomPreview']> =>
      hostCall<Awaited<ReturnType<AppIconApi['readCustomPreview']>>>('appIcon.readCustomPreview'),
    removeCustom: async (): Promise<void> => {
      await hostCall<null>('appIcon.removeCustom')
    }
  },
  smoke: async () => {
    const preview = await hostCall<string | null>('appIcon.readCustomPreview')
    return { appIconHasCustomPreview: preview !== null }
  }
}

export default registration
