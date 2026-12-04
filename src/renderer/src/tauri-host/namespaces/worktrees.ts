import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type WorktreeApi = PreloadApi['worktrees']
type WorktreeFn<K extends keyof WorktreeApi> =
  NonNullable<WorktreeApi[K]> extends (...args: infer A) => infer R ? (...args: A) => R : never

const registration: NamespaceRegistration = {
  namespace: 'worktrees',
  members: {
    listDetected: (args: Parameters<WorktreeApi['listDetected']>[0]) =>
      hostCall<Awaited<ReturnType<WorktreeApi['listDetected']>>>('worktrees.listDetected', args),
    cancelListDetected: async (
      args: Parameters<WorktreeFn<'cancelListDetected'>>[0]
    ): Promise<void> => {
      await hostCall<null>('worktrees.cancelListDetected', args)
    },
    listKnownForExecutionHost: (args: Parameters<WorktreeFn<'listKnownForExecutionHost'>>[0]) =>
      hostCall<Awaited<ReturnType<WorktreeFn<'listKnownForExecutionHost'>>>>(
        'worktrees.listKnownForExecutionHost',
        args
      ),
    forgetRemovedForExecutionHost: (
      args: Parameters<WorktreeFn<'forgetRemovedForExecutionHost'>>[0]
    ) =>
      hostCall<Awaited<ReturnType<WorktreeFn<'forgetRemovedForExecutionHost'>>>>(
        'worktrees.forgetRemovedForExecutionHost',
        args
      ),
    listLineage: () =>
      hostCall<Awaited<ReturnType<WorktreeApi['listLineage']>>>('worktrees.listLineage'),
    listRetiredNames: (args: Parameters<WorktreeApi['listRetiredNames']>[0]) =>
      hostCall<Awaited<ReturnType<WorktreeApi['listRetiredNames']>>>(
        'worktrees.listRetiredNames',
        args
      ),
    create: (args: Parameters<WorktreeApi['create']>[0]) =>
      hostCall<Awaited<ReturnType<WorktreeApi['create']>>>('worktrees.create', args),
    remove: (args: Parameters<WorktreeApi['remove']>[0]) =>
      hostCall<Awaited<ReturnType<WorktreeApi['remove']>>>('worktrees.remove', args),
    forgetLocal: (args: Parameters<WorktreeApi['forgetLocal']>[0]) =>
      hostCall<Awaited<ReturnType<WorktreeApi['forgetLocal']>>>('worktrees.forgetLocal', args),
    forceDeletePreservedBranch: (args: Parameters<WorktreeApi['forceDeletePreservedBranch']>[0]) =>
      hostCall<Awaited<ReturnType<WorktreeApi['forceDeletePreservedBranch']>>>(
        'worktrees.forceDeletePreservedBranch',
        args
      ),
    previewNestedRemoval: (args: Parameters<WorktreeFn<'previewNestedRemoval'>>[0]) =>
      hostCall<Awaited<ReturnType<WorktreeFn<'previewNestedRemoval'>>>>(
        'worktrees.previewNestedRemoval',
        args
      ),
    updateMeta: (args: Parameters<WorktreeApi['updateMeta']>[0]) =>
      hostCall<Awaited<ReturnType<WorktreeApi['updateMeta']>>>('worktrees.updateMeta', args),
    updateLineage: (args: Parameters<WorktreeApi['updateLineage']>[0]) =>
      hostCall<Awaited<ReturnType<WorktreeApi['updateLineage']>>>('worktrees.updateLineage', args),
    persistSortOrder: async (
      args: Parameters<WorktreeApi['persistSortOrder']>[0]
    ): Promise<void> => {
      await hostCall<null>('worktrees.persistSortOrder', args)
    },
    prefetchCreateBase: async (
      args: Parameters<WorktreeApi['prefetchCreateBase']>[0]
    ): Promise<void> => {
      await hostCall<null>('worktrees.prefetchCreateBase', args)
    },
    resolvePrBase: (args: Parameters<WorktreeApi['resolvePrBase']>[0]) =>
      hostCall<Awaited<ReturnType<WorktreeApi['resolvePrBase']>>>('worktrees.resolvePrBase', args),
    resolveMrBase: (args: Parameters<WorktreeApi['resolveMrBase']>[0]) =>
      hostCall<Awaited<ReturnType<WorktreeApi['resolveMrBase']>>>('worktrees.resolveMrBase', args),
    getBranchRenameFailureOutput: (
      args: Parameters<WorktreeApi['getBranchRenameFailureOutput']>[0]
    ) =>
      hostCall<Awaited<ReturnType<WorktreeApi['getBranchRenameFailureOutput']>>>(
        'worktrees.getBranchRenameFailureOutput',
        args
      ),
    onCreateProgress: (callback: Parameters<WorktreeApi['onCreateProgress']>[0]) =>
      hostSubscribe('worktrees:createProgress', callback),
    onChanged: (callback: Parameters<WorktreeApi['onChanged']>[0]) =>
      hostSubscribe('worktrees:changed', callback),
    onGitStatusMetadataChanged: (
      callback: Parameters<WorktreeApi['onGitStatusMetadataChanged']>[0]
    ) => hostSubscribe('worktrees:gitStatusMetadataChanged', callback),
    onHeadIdentitiesChanged: (callback: Parameters<WorktreeApi['onHeadIdentitiesChanged']>[0]) =>
      hostSubscribe('worktrees:headIdentitiesChanged', callback),
    onMetadataSet: (callback: Parameters<WorktreeFn<'onMetadataSet'>>[0]) =>
      hostSubscribe('worktrees:metadataSet', callback),
    onBaseStatus: (callback: Parameters<WorktreeApi['onBaseStatus']>[0]) =>
      hostSubscribe('worktrees:baseStatus', callback),
    onRemoteBranchConflict: (callback: Parameters<WorktreeApi['onRemoteBranchConflict']>[0]) =>
      hostSubscribe('worktrees:remoteBranchConflict', callback),
    onBranchAutoRenameAttempt: (
      callback: Parameters<WorktreeApi['onBranchAutoRenameAttempt']>[0]
    ) => hostSubscribe('worktrees:branchAutoRenameAttempt', callback)
  },
  smoke: async () => {
    const lineage = await hostCall<{ installationId?: string }>('worktrees.listLineage')
    return { worktreesLineageLoaded: typeof lineage.installationId === 'string' }
  }
}

export default registration
