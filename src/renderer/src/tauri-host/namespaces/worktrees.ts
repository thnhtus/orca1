import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type WorktreeApi = PreloadApi['worktrees']

const registration: NamespaceRegistration = {
  namespace: 'worktrees',
  members: {
    listDetected: (args: Parameters<WorktreeApi['listDetected']>[0]) =>
      hostCall<Awaited<ReturnType<WorktreeApi['listDetected']>>>('worktrees.listDetected', args),
    listLineage: () =>
      hostCall<Awaited<ReturnType<WorktreeApi['listLineage']>>>('worktrees.listLineage'),
    listRetiredNames: (args: { repoId: string }) =>
      hostCall<Awaited<ReturnType<WorktreeApi['listRetiredNames']>>>(
        'worktrees.listRetiredNames',
        args
      )
  },
  smoke: async () => {
    const lineage = await hostCall<{ installationId?: string }>('worktrees.listLineage')
    return { worktreesLineageLoaded: typeof lineage.installationId === 'string' }
  }
}

export default registration
