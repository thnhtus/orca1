import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type UpdaterApi = PreloadApi['updater']

const registration: NamespaceRegistration = {
  namespace: 'updater',
  members: {
    getVersion: () => hostCall<Awaited<ReturnType<UpdaterApi['getVersion']>>>('updater.getVersion'),
    getStatus: () => hostCall<Awaited<ReturnType<UpdaterApi['getStatus']>>>('updater.getStatus'),
    check: (options?: Parameters<UpdaterApi['check']>[0]) =>
      hostCall<Awaited<ReturnType<UpdaterApi['check']>>>('updater.check', options ?? {}),
    download: () => hostCall<Awaited<ReturnType<UpdaterApi['download']>>>('updater.download'),
    quitAndInstall: () =>
      hostCall<Awaited<ReturnType<UpdaterApi['quitAndInstall']>>>('updater.quitAndInstall'),
    dismissNudge: () =>
      hostCall<Awaited<ReturnType<UpdaterApi['dismissNudge']>>>('updater.dismissNudge'),
    dismissAvailableUpdate: () =>
      hostCall<Awaited<ReturnType<UpdaterApi['dismissAvailableUpdate']>>>(
        'updater.dismissAvailableUpdate'
      ),
    snoozeRequiredUpdate: () =>
      hostCall<Awaited<ReturnType<UpdaterApi['snoozeRequiredUpdate']>>>(
        'updater.snoozeRequiredUpdate'
      ),
    getLinuxPackageInstallInstructions: () =>
      hostCall<Awaited<ReturnType<UpdaterApi['getLinuxPackageInstallInstructions']>>>(
        'updater.getLinuxPackageInstallInstructions'
      ),
    showLinuxPackage: () =>
      hostCall<Awaited<ReturnType<UpdaterApi['showLinuxPackage']>>>('updater.showLinuxPackage'),
    listBuilds: (
      channel: Parameters<UpdaterApi['listBuilds']>[0],
      options?: Parameters<UpdaterApi['listBuilds']>[1]
    ) =>
      hostCall<Awaited<ReturnType<UpdaterApi['listBuilds']>>>('updater.listBuilds', {
        channel,
        options
      }),
    onStatus: (callback: Parameters<UpdaterApi['onStatus']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<UpdaterApi['onStatus']>[0]>[0]>(
        'updater:status',
        callback
      ),
    onClearDismissal: (callback: Parameters<UpdaterApi['onClearDismissal']>[0]): (() => void) =>
      hostSubscribe<void>('updater:clearDismissal', callback)
  }
}

export default registration
