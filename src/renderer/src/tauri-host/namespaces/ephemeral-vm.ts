import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type EphemeralVmApi = PreloadApi['ephemeralVm']

const registration: NamespaceRegistration = {
  namespace: 'ephemeralVm',
  members: {
    listRecipes: (args: Parameters<EphemeralVmApi['listRecipes']>[0]) =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['listRecipes']>>>('ephemeralVm.listRecipes', args),
    listRecipeCatalog: () =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['listRecipeCatalog']>>>(
        'ephemeralVm.listRecipeCatalog'
      ),
    listCredentialEnvNames: () =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['listCredentialEnvNames']>>>(
        'ephemeralVm.listCredentialEnvNames'
      ),
    doctor: (args: Parameters<EphemeralVmApi['doctor']>[0]) =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['doctor']>>>('ephemeralVm.doctor', args),
    provision: (args: Parameters<EphemeralVmApi['provision']>[0]) =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['provision']>>>('ephemeralVm.provision', args),
    cancelProvision: (args: Parameters<EphemeralVmApi['cancelProvision']>[0]) =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['cancelProvision']>>>(
        'ephemeralVm.cancelProvision',
        args
      ),
    onProvisionEvent: (callback: Parameters<EphemeralVmApi['onProvisionEvent']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<EphemeralVmApi['onProvisionEvent']>[0]>[0]>(
        'ephemeralVm:provisionEvent',
        callback
      ),
    listRuntimes: () =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['listRuntimes']>>>('ephemeralVm.listRuntimes'),
    attachWorkspace: (args: Parameters<EphemeralVmApi['attachWorkspace']>[0]) =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['attachWorkspace']>>>(
        'ephemeralVm.attachWorkspace',
        args
      ),
    resumeWorkspace: (args: Parameters<EphemeralVmApi['resumeWorkspace']>[0]) =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['resumeWorkspace']>>>(
        'ephemeralVm.resumeWorkspace',
        args
      ),
    suspendWorkspace: (args: Parameters<EphemeralVmApi['suspendWorkspace']>[0]) =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['suspendWorkspace']>>>(
        'ephemeralVm.suspendWorkspace',
        args
      ),
    onRuntimesChanged: (
      callback: Parameters<EphemeralVmApi['onRuntimesChanged']>[0]
    ): (() => void) => hostSubscribe<void>('ephemeralVm:runtimesChanged', callback),
    cleanup: (args: Parameters<EphemeralVmApi['cleanup']>[0]) =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['cleanup']>>>('ephemeralVm.cleanup', args),
    stopCleanup: (args: Parameters<EphemeralVmApi['stopCleanup']>[0]) =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['stopCleanup']>>>('ephemeralVm.stopCleanup', args),
    forgetRuntime: (args: Parameters<EphemeralVmApi['forgetRuntime']>[0]) =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['forgetRuntime']>>>(
        'ephemeralVm.forgetRuntime',
        args
      ),
    getCleanupCommand: (args: Parameters<EphemeralVmApi['getCleanupCommand']>[0]) =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['getCleanupCommand']>>>(
        'ephemeralVm.getCleanupCommand',
        args
      ),
    publishPendingCheckouts: (
      checkouts: Parameters<EphemeralVmApi['publishPendingCheckouts']>[0]
    ): void => {
      void hostCall<void>('ephemeralVm.publishPendingCheckouts', { checkouts }).catch(() => {})
    },
    listPendingCheckouts: () =>
      hostCall<Awaited<ReturnType<EphemeralVmApi['listPendingCheckouts']>>>(
        'ephemeralVm.listPendingCheckouts'
      ),
    onPendingCheckoutsChanged: (
      callback: Parameters<EphemeralVmApi['onPendingCheckoutsChanged']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<EphemeralVmApi['onPendingCheckoutsChanged']>[0]>[0]>(
        'ephemeralVm:pendingCheckoutsChanged',
        callback
      )
  }
}

export default registration
