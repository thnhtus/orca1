import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type SkillsApi = PreloadApi['skills']

const registration: NamespaceRegistration = {
  namespace: 'skills',
  members: {
    discover: (target?: Parameters<SkillsApi['discover']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['discover']>>>('skills.discover', target ?? {}),
    bundledPlan: (request?: Parameters<SkillsApi['bundledPlan']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['bundledPlan']>>>('skills.bundledPlan', request ?? {}),
    bundledExecute: (request: Parameters<SkillsApi['bundledExecute']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['bundledExecute']>>>('skills.bundledExecute', request),
    bundledAutoUpdate: (request: Parameters<SkillsApi['bundledAutoUpdate']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['bundledAutoUpdate']>>>(
        'skills.bundledAutoUpdate',
        request
      ),
    prepareShare: (input: Parameters<SkillsApi['prepareShare']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['prepareShare']>>>('skills.prepareShare', input),
    publishShare: (input: Parameters<SkillsApi['publishShare']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['publishShare']>>>('skills.publishShare', input),
    cancelShare: (preparationId: Parameters<SkillsApi['cancelShare']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['cancelShare']>>>('skills.cancelShare', {
        preparationId
      }),
    releaseShare: (preparationId: Parameters<SkillsApi['releaseShare']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['releaseShare']>>>('skills.releaseShare', {
        preparationId
      }),
    resolveShare: (shareId: Parameters<SkillsApi['resolveShare']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['resolveShare']>>>('skills.resolveShare', { shareId }),
    installShare: (input: Parameters<SkillsApi['installShare']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['installShare']>>>('skills.installShare', input),
    installBundleShare: (input: Parameters<SkillsApi['installBundleShare']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['installBundleShare']>>>(
        'skills.installBundleShare',
        input
      ),
    installBundlePackageVersion: (input: Parameters<SkillsApi['installBundlePackageVersion']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['installBundlePackageVersion']>>>(
        'skills.installBundlePackageVersion',
        input
      ),
    installPackageVersion: (input: Parameters<SkillsApi['installPackageVersion']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['installPackageVersion']>>>(
        'skills.installPackageVersion',
        input
      ),
    cancelInstall: (input: Parameters<SkillsApi['cancelInstall']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['cancelInstall']>>>('skills.cancelInstall', input),
    previewInstall: (input: Parameters<SkillsApi['previewInstall']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['previewInstall']>>>('skills.previewInstall', input),
    previewBundleInstall: (input: Parameters<SkillsApi['previewBundleInstall']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['previewBundleInstall']>>>(
        'skills.previewBundleInstall',
        input
      ),
    removeInstall: (input: Parameters<SkillsApi['removeInstall']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['removeInstall']>>>('skills.removeInstall', input),
    deleteSupported: () =>
      hostCall<Awaited<ReturnType<SkillsApi['deleteSupported']>>>('skills.deleteSupported'),
    previewDelete: (request: Parameters<SkillsApi['previewDelete']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['previewDelete']>>>('skills.previewDelete', request),
    delete: (request: Parameters<SkillsApi['delete']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['delete']>>>('skills.delete', request),
    listManagedInstalls: (environmentId?: Parameters<SkillsApi['listManagedInstalls']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['listManagedInstalls']>>>(
        'skills.listManagedInstalls',
        {
          environmentId
        }
      ),
    getPackage: (packageId: Parameters<SkillsApi['getPackage']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['getPackage']>>>('skills.getPackage', { packageId }),
    listOwnedShares: () =>
      hostCall<Awaited<ReturnType<SkillsApi['listOwnedShares']>>>('skills.listOwnedShares'),
    revokeShare: (shareId: Parameters<SkillsApi['revokeShare']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['revokeShare']>>>('skills.revokeShare', { shareId }),
    deletePackage: (packageId: Parameters<SkillsApi['deletePackage']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['deletePackage']>>>('skills.deletePackage', {
        packageId
      }),
    listWslDistros: (environmentId?: Parameters<SkillsApi['listWslDistros']>[0]) =>
      hostCall<Awaited<ReturnType<SkillsApi['listWslDistros']>>>('skills.listWslDistros', {
        environmentId
      }),
    onInstallProgress: (callback: Parameters<SkillsApi['onInstallProgress']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<SkillsApi['onInstallProgress']>[0]>[0]>(
        'skills:installProgress',
        callback
      ),
    onShareProgress: (callback: Parameters<SkillsApi['onShareProgress']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<SkillsApi['onShareProgress']>[0]>[0]>(
        'skills:shareProgress',
        callback
      )
  }
}

export default registration
