import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type GoogleSetupApi = PreloadApi['googleSetup']

const registration: NamespaceRegistration = {
  namespace: 'googleSetup',
  members: {
    pickClientFile: () =>
      hostCall<Awaited<ReturnType<GoogleSetupApi['pickClientFile']>>>('googleSetup.pickClientFile'),
    saveAppFile: (args: Parameters<GoogleSetupApi['saveAppFile']>[0]) =>
      hostCall<Awaited<ReturnType<GoogleSetupApi['saveAppFile']>>>('googleSetup.saveAppFile', args),
    watchDownloads: () =>
      hostCall<Awaited<ReturnType<GoogleSetupApi['watchDownloads']>>>('googleSetup.watchDownloads'),
    stopWatchingDownloads: async (): Promise<void> => {
      await hostCall<null>('googleSetup.stopWatchingDownloads')
    },
    findDownloadedKey: (args: Parameters<GoogleSetupApi['findDownloadedKey']>[0]) =>
      hostCall<Awaited<ReturnType<GoogleSetupApi['findDownloadedKey']>>>(
        'googleSetup.findDownloadedKey',
        args
      )
  }
}

export default registration
