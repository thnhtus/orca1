import type { PreloadApi } from '../../../../preload/api-types'
import type { GitDiffResult } from '../../../../shared/git/diff/git-diff-compare-types'
import type {
  GitConflictOperation,
  GitStatusResult
} from '../../../../shared/git/status/git-status-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type GitApi = PreloadApi['git']

const registration: NamespaceRegistration = {
  namespace: 'git',
  members: {
    status: (args: Parameters<GitApi['status']>[0]): Promise<GitStatusResult> =>
      hostCall<GitStatusResult>('git.status', args),
    diff: (args: Parameters<GitApi['diff']>[0]): Promise<GitDiffResult> =>
      hostCall<GitDiffResult>('git.diff', args),
    stage: async (args: Parameters<GitApi['stage']>[0]): Promise<void> => {
      await hostCall<null>('git.stage', args)
    },
    unstage: async (args: Parameters<GitApi['unstage']>[0]): Promise<void> => {
      await hostCall<null>('git.unstage', args)
    },
    bulkStage: async (args: Parameters<GitApi['bulkStage']>[0]): Promise<void> => {
      await hostCall<null>('git.bulkStage', args)
    },
    bulkUnstage: async (args: Parameters<GitApi['bulkUnstage']>[0]): Promise<void> => {
      await hostCall<null>('git.bulkUnstage', args)
    },
    discard: async (args: Parameters<GitApi['discard']>[0]): Promise<void> => {
      await hostCall<null>('git.discard', args)
    },
    commit: (
      args: Parameters<GitApi['commit']>[0]
    ): Promise<{ success: boolean; error?: string }> =>
      hostCall<{ success: boolean; error?: string }>('git.commit', args),
    abortMerge: async (args: Parameters<GitApi['abortMerge']>[0]): Promise<void> => {
      await hostCall<null>('git.abortMerge', args)
    },
    abortRebase: async (args: Parameters<GitApi['abortRebase']>[0]): Promise<void> => {
      await hostCall<null>('git.abortRebase', args)
    },
    conflictOperation: (args: {
      worktreePath: string
      connectionId?: string
    }): Promise<GitConflictOperation> =>
      hostCall<GitConflictOperation>('git.conflictOperation', args),
    checkIgnored: (args: {
      worktreePath: string
      paths: string[]
      connectionId?: string
    }): Promise<string[]> => hostCall<string[]>('git.checkIgnored', args)
  }
}

export default registration
