import type { PreloadApi } from '../../../../preload/api-types'
import type { GitBlameResult } from '../../../../shared/git/blame/git-blame-types'
import type { GitCommitActionResult } from '../../../../shared/git/commands/git-commit-action'
import type { GitDiffResult } from '../../../../shared/git/diff/git-diff-compare-types'
import type {
  GitHistoryItemRef,
  GitHistoryResult
} from '../../../../shared/git/history/git-history-types'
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
    }): Promise<string[]> => hostCall<string[]>('git.checkIgnored', args),
    fetch: async (args: Parameters<GitApi['fetch']>[0]): Promise<void> => {
      await hostCall<null>('git.fetch', args)
    },
    push: async (args: Parameters<GitApi['push']>[0]): Promise<void> => {
      await hostCall<null>('git.push', args)
    },
    pull: async (args: Parameters<GitApi['pull']>[0]): Promise<void> => {
      await hostCall<null>('git.pull', args)
    },
    createBranch: (args: Parameters<GitApi['createBranch']>[0]): Promise<GitCommitActionResult> =>
      hostCall<GitCommitActionResult>('git.createBranch', args),
    refs: (args: Parameters<GitApi['refs']>[0]): Promise<GitHistoryItemRef[]> =>
      hostCall<GitHistoryItemRef[]>('git.refs', args),
    history: (args: Parameters<GitApi['history']>[0]): Promise<GitHistoryResult> =>
      hostCall<GitHistoryResult>('git.history', args),
    blame: (args: Parameters<GitApi['blame']>[0]): Promise<GitBlameResult> =>
      hostCall<GitBlameResult>('git.blame', args)
  }
}

export default registration
