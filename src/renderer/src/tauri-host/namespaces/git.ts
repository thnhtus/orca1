import type { PreloadApi } from '../../../../preload/api-types'
import type { GitBlameResult } from '../../../../shared/git/blame/git-blame-types'
import type { GitCommitActionResult } from '../../../../shared/git/commands/git-commit-action'
import type { GitMutationInFlight } from '../../../../shared/git/commands/git-mutation-in-flight'
import type {
  GitBranchCompareResult,
  GitCommitCompareResult,
  GitDiffResult
} from '../../../../shared/git/diff/git-diff-compare-types'
import type {
  GitHistoryItemRef,
  GitHistoryResult
} from '../../../../shared/git/history/git-history-types'
import type {
  ContinueRebaseResult,
  GitConflictOperation,
  GitStatusResult,
  GitUpstreamStatus,
  RebaseFromBaseResult
} from '../../../../shared/git/status/git-status-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type GitApi = PreloadApi['git']

const registration: NamespaceRegistration = {
  namespace: 'git',
  members: {
    status: (args: Parameters<GitApi['status']>[0]): Promise<GitStatusResult> =>
      hostCall<GitStatusResult>('git.status', args),
    submoduleStatus: (args: Parameters<GitApi['submoduleStatus']>[0]): Promise<GitStatusResult> =>
      hostCall<GitStatusResult>('git.submoduleStatus', args),
    diff: (args: Parameters<GitApi['diff']>[0]): Promise<GitDiffResult> =>
      hostCall<GitDiffResult>('git.diff', args),
    branchCompare: (
      args: Parameters<GitApi['branchCompare']>[0]
    ): Promise<GitBranchCompareResult> =>
      hostCall<GitBranchCompareResult>('git.branchCompare', args),
    commitCompare: (
      args: Parameters<GitApi['commitCompare']>[0]
    ): Promise<GitCommitCompareResult> =>
      hostCall<GitCommitCompareResult>('git.commitCompare', args),
    upstreamStatus: (args: Parameters<GitApi['upstreamStatus']>[0]): Promise<GitUpstreamStatus> =>
      hostCall<GitUpstreamStatus>('git.upstreamStatus', args),
    branchDiff: (args: Parameters<GitApi['branchDiff']>[0]): Promise<GitDiffResult> =>
      hostCall<GitDiffResult>('git.branchDiff', args),
    commitDiff: (args: Parameters<GitApi['commitDiff']>[0]): Promise<GitDiffResult> =>
      hostCall<GitDiffResult>('git.commitDiff', args),
    mutationInFlight: (
      args: Parameters<GitApi['mutationInFlight']>[0]
    ): Promise<GitMutationInFlight> => hostCall<GitMutationInFlight>('git.mutationInFlight', args),
    remoteFileUrl: (args: Parameters<GitApi['remoteFileUrl']>[0]): Promise<string | null> =>
      hostCall<string | null>('git.remoteFileUrl', args),
    remoteCommitUrl: (args: Parameters<GitApi['remoteCommitUrl']>[0]): Promise<string | null> =>
      hostCall<string | null>('git.remoteCommitUrl', args),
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
    bulkDiscard: async (args: Parameters<GitApi['bulkDiscard']>[0]): Promise<void> => {
      await hostCall<null>('git.bulkDiscard', args)
    },
    appendGitignore: (args: Parameters<GitApi['appendGitignore']>[0]): Promise<boolean> =>
      hostCall<boolean>('git.appendGitignore', args),
    resolveConflict: async (args: Parameters<GitApi['resolveConflict']>[0]): Promise<void> => {
      await hostCall<null>('git.resolveConflict', args)
    },
    commit: (
      args: Parameters<GitApi['commit']>[0]
    ): Promise<{ success: boolean; error?: string }> =>
      hostCall<{ success: boolean; error?: string }>('git.commit', args),
    completeMerge: (
      args: Parameters<GitApi['completeMerge']>[0]
    ): Promise<{ success: boolean; error?: string }> =>
      hostCall<{ success: boolean; error?: string }>('git.completeMerge', args),
    abortMerge: async (args: Parameters<GitApi['abortMerge']>[0]): Promise<void> => {
      await hostCall<null>('git.abortMerge', args)
    },
    abortRebase: async (args: Parameters<GitApi['abortRebase']>[0]): Promise<void> => {
      await hostCall<null>('git.abortRebase', args)
    },
    continueRebase: (
      args: Parameters<GitApi['continueRebase']>[0]
    ): Promise<ContinueRebaseResult> => hostCall<ContinueRebaseResult>('git.continueRebase', args),
    rebaseAutoStash: (args: Parameters<GitApi['rebaseAutoStash']>[0]): Promise<boolean> =>
      hostCall<boolean>('git.rebaseAutoStash', args),
    rebaseFromBase: (
      args: Parameters<GitApi['rebaseFromBase']>[0]
    ): Promise<RebaseFromBaseResult> => hostCall<RebaseFromBaseResult>('git.rebaseFromBase', args),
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
    fastForward: async (args: Parameters<GitApi['fastForward']>[0]): Promise<void> => {
      await hostCall<null>('git.fastForward', args)
    },
    createBranch: (args: Parameters<GitApi['createBranch']>[0]): Promise<GitCommitActionResult> =>
      hostCall<GitCommitActionResult>('git.createBranch', args),
    cherryPick: (args: Parameters<GitApi['cherryPick']>[0]): Promise<GitCommitActionResult> =>
      hostCall<GitCommitActionResult>('git.cherryPick', args),
    revert: (args: Parameters<GitApi['revert']>[0]): Promise<GitCommitActionResult> =>
      hostCall<GitCommitActionResult>('git.revert', args),
    sequencerAbort: async (args: Parameters<GitApi['sequencerAbort']>[0]): Promise<void> => {
      await hostCall<null>('git.sequencerAbort', args)
    },
    sequencerContinue: (
      args: Parameters<GitApi['sequencerContinue']>[0]
    ): Promise<GitCommitActionResult | void> =>
      hostCall<GitCommitActionResult>('git.sequencerContinue', args),
    refs: (args: Parameters<GitApi['refs']>[0]): Promise<GitHistoryItemRef[]> =>
      hostCall<GitHistoryItemRef[]>('git.refs', args),
    history: (args: Parameters<GitApi['history']>[0]): Promise<GitHistoryResult> =>
      hostCall<GitHistoryResult>('git.history', args),
    blame: (args: Parameters<GitApi['blame']>[0]): Promise<GitBlameResult> =>
      hostCall<GitBlameResult>('git.blame', args)
  }
}

export default registration
