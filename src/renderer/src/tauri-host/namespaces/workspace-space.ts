import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type WorkspaceSpaceApi = PreloadApi['workspaceSpace']
type RevealWorktreePayload = {
  worktreeId: string
  executionHostId?: Parameters<NonNullable<WorkspaceSpaceApi['revealWorktree']>>[1]
  change?: Parameters<NonNullable<WorkspaceSpaceApi['revealWorktree']>>[2]
}
type IssueRefreshPayload = {
  worktreeId: string
  executionHostId?: Parameters<NonNullable<WorkspaceSpaceApi['requestIssueRefresh']>>[1]
}

const registration: NamespaceRegistration = {
  namespace: 'workspaceSpace',
  members: {
    analyze: () =>
      hostCall<Awaited<ReturnType<WorkspaceSpaceApi['analyze']>>>('workspaceSpace.analyze'),
    getCachedAnalysis: () =>
      hostCall<Awaited<ReturnType<WorkspaceSpaceApi['getCachedAnalysis']>>>(
        'workspaceSpace.getCachedAnalysis'
      ),
    cancel: () =>
      hostCall<Awaited<ReturnType<WorkspaceSpaceApi['cancel']>>>('workspaceSpace.cancel'),
    onProgress: (callback: Parameters<WorkspaceSpaceApi['onProgress']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<WorkspaceSpaceApi['onProgress']>[0]>[0]>(
        'workspaceSpace:progress',
        callback
      ),
    openWindow: () =>
      hostCall<Awaited<ReturnType<NonNullable<WorkspaceSpaceApi['openWindow']>>>>(
        'workspaceSpace.openWindow'
      ),
    publishWindowState: (
      state: Parameters<NonNullable<WorkspaceSpaceApi['publishWindowState']>>[0]
    ) =>
      hostCall<Awaited<ReturnType<NonNullable<WorkspaceSpaceApi['publishWindowState']>>>>(
        'workspaceSpace.publishWindowState',
        { state }
      ),
    requestWindowState: () =>
      hostCall<Awaited<ReturnType<NonNullable<WorkspaceSpaceApi['requestWindowState']>>>>(
        'workspaceSpace.requestWindowState'
      ),
    onWindowStateRequested: (
      callback: Parameters<NonNullable<WorkspaceSpaceApi['onWindowStateRequested']>>[0]
    ): (() => void) => hostSubscribe<void>('workspaceSpace:windowStateRequested', callback),
    onWindowClosed: (
      callback: Parameters<NonNullable<WorkspaceSpaceApi['onWindowClosed']>>[0]
    ): (() => void) => hostSubscribe<void>('workspaceSpace:windowClosed', callback),
    onWindowState: (
      callback: Parameters<NonNullable<WorkspaceSpaceApi['onWindowState']>>[0]
    ): (() => void) => hostSubscribe<unknown>('workspaceSpace:windowState', callback),
    revealWorktree: (
      worktreeId: Parameters<NonNullable<WorkspaceSpaceApi['revealWorktree']>>[0],
      executionHostId?: Parameters<NonNullable<WorkspaceSpaceApi['revealWorktree']>>[1],
      change?: Parameters<NonNullable<WorkspaceSpaceApi['revealWorktree']>>[2]
    ) =>
      hostCall<Awaited<ReturnType<NonNullable<WorkspaceSpaceApi['revealWorktree']>>>>(
        'workspaceSpace.revealWorktree',
        { worktreeId, executionHostId, change }
      ),
    onRevealWorktree: (
      callback: Parameters<NonNullable<WorkspaceSpaceApi['onRevealWorktree']>>[0]
    ): (() => void) =>
      hostSubscribe<RevealWorktreePayload>('workspaceSpace:revealWorktree', (payload) => {
        callback(payload.worktreeId, payload.executionHostId, payload.change)
      }),
    requestWorktreeRefresh: () =>
      hostCall<Awaited<ReturnType<NonNullable<WorkspaceSpaceApi['requestWorktreeRefresh']>>>>(
        'workspaceSpace.requestWorktreeRefresh'
      ),
    onWorktreeRefreshRequested: (
      callback: Parameters<NonNullable<WorkspaceSpaceApi['onWorktreeRefreshRequested']>>[0]
    ): (() => void) => hostSubscribe<void>('workspaceSpace:worktreeRefreshRequested', callback),
    requestIssueRefresh: (
      worktreeId: Parameters<NonNullable<WorkspaceSpaceApi['requestIssueRefresh']>>[0],
      executionHostId?: Parameters<NonNullable<WorkspaceSpaceApi['requestIssueRefresh']>>[1]
    ) =>
      hostCall<Awaited<ReturnType<NonNullable<WorkspaceSpaceApi['requestIssueRefresh']>>>>(
        'workspaceSpace.requestIssueRefresh',
        { worktreeId, executionHostId }
      ),
    onIssueRefreshRequested: (
      callback: Parameters<NonNullable<WorkspaceSpaceApi['onIssueRefreshRequested']>>[0]
    ): (() => void) =>
      hostSubscribe<IssueRefreshPayload>('workspaceSpace:issueRefreshRequested', (payload) => {
        callback(payload.worktreeId, payload.executionHostId)
      }),
    publishWindowAnalysis: (
      analysis: Parameters<NonNullable<WorkspaceSpaceApi['publishWindowAnalysis']>>[0]
    ) =>
      hostCall<Awaited<ReturnType<NonNullable<WorkspaceSpaceApi['publishWindowAnalysis']>>>>(
        'workspaceSpace.publishWindowAnalysis',
        { analysis }
      ),
    onWindowAnalysis: (
      callback: Parameters<NonNullable<WorkspaceSpaceApi['onWindowAnalysis']>>[0]
    ): (() => void) =>
      hostSubscribe<
        Parameters<Parameters<NonNullable<WorkspaceSpaceApi['onWindowAnalysis']>>[0]>[0]
      >('workspaceSpace:windowAnalysis', callback)
  },
  smoke: async () => {
    const analysis = await hostCall<Awaited<ReturnType<WorkspaceSpaceApi['getCachedAnalysis']>>>(
      'workspaceSpace.getCachedAnalysis'
    )
    return { workspaceSpaceCachedAnalysis: analysis === null ? 'empty' : 'cached' }
  }
}

export default registration
