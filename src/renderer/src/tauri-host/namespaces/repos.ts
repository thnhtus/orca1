import type { PreloadApi } from '../../../../preload/api-types'
import type { Repo } from '../../../../shared/repository/repo-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type ReposApi = PreloadApi['repos']

const registration: NamespaceRegistration = {
  namespace: 'repos',
  members: {
    list: () => hostCall<Repo[]>('repos.list'),
    listWslMoved: (): ReturnType<ReposApi['listWslMoved']> =>
      hostCall<Awaited<ReturnType<ReposApi['listWslMoved']>>>('repos.listWslMoved'),
    listHostCatalogSnapshots: (): ReturnType<ReposApi['listHostCatalogSnapshots']> =>
      hostCall<Awaited<ReturnType<ReposApi['listHostCatalogSnapshots']>>>(
        'repos.listHostCatalogSnapshots'
      ),
    add: (args: Parameters<ReposApi['add']>[0]) =>
      hostCall<Awaited<ReturnType<ReposApi['add']>>>('repos.add', args),
    update: (args: Parameters<ReposApi['update']>[0]) =>
      hostCall<Awaited<ReturnType<ReposApi['update']>>>('repos.update', args),
    isGitAvailable: (): Promise<boolean> => hostCall<boolean>('repos.isGitAvailable'),
    getDefaultCreateProjectParent: (): Promise<string> =>
      hostCall<string>('repos.getDefaultCreateProjectParent'),
    reorder: (args: { orderedIds: string[] }): Promise<{ status: 'applied' | 'rejected' }> =>
      hostCall<{ status: 'applied' | 'rejected' }>('repos.reorder', args),
    reorderForHost: (args: {
      orderedIds: string[]
      hostId: string
    }): Promise<{ status: 'applied' | 'rejected' }> =>
      hostCall<{ status: 'applied' | 'rejected' }>('repos.reorderForHost', args),
    removeForHost: (args: { repoId: string; hostId: string }): Promise<void> =>
      hostCall<void>('repos.removeForHost', args),
    pickFolder: (): Promise<string | null> => hostCall<string | null>('repos.pickFolder'),
    pickFolders: (): Promise<string[]> => hostCall<string[]>('repos.pickFolders'),
    pickDirectory: (): Promise<string | null> => hostCall<string | null>('repos.pickDirectory'),
    clone: (args: Parameters<ReposApi['clone']>[0]) =>
      hostCall<Awaited<ReturnType<ReposApi['clone']>>>('repos.clone', args),
    checkCloneTarget: (args: Parameters<ReposApi['checkCloneTarget']>[0]) =>
      hostCall<Awaited<ReturnType<ReposApi['checkCloneTarget']>>>('repos.checkCloneTarget', args),
    cloneAbort: () => hostCall<void>('repos.cloneAbort'),
    create: (args: Parameters<ReposApi['create']>[0]) =>
      hostCall<Awaited<ReturnType<ReposApi['create']>>>('repos.create', args),
    onCloneProgress: (callback: Parameters<ReposApi['onCloneProgress']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<ReposApi['onCloneProgress']>[0]>[0]>(
        'repos:cloneProgress',
        callback
      ),
    getBaseRefDefault: (args: Parameters<ReposApi['getBaseRefDefault']>[0]) =>
      hostCall<Awaited<ReturnType<ReposApi['getBaseRefDefault']>>>('repos.getBaseRefDefault', args),
    searchBaseRefs: (args: Parameters<ReposApi['searchBaseRefs']>[0]) =>
      hostCall<Awaited<ReturnType<ReposApi['searchBaseRefs']>>>('repos.searchBaseRefs', args),
    searchBaseRefDetails: (args: Parameters<ReposApi['searchBaseRefDetails']>[0]) =>
      hostCall<Awaited<ReturnType<ReposApi['searchBaseRefDetails']>>>(
        'repos.searchBaseRefDetails',
        args
      ),
    onChanged: (callback: () => void) => hostSubscribe('repos:changed', callback)
  },
  smoke: async () => {
    const [repos, gitAvailable] = await Promise.all([
      hostCall<Repo[]>('repos.list'),
      hostCall<boolean>('repos.isGitAvailable')
    ])
    return { reposCount: repos.length, gitAvailable }
  }
}

export default registration
