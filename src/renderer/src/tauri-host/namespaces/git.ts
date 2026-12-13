import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type GitApi = PreloadApi['git']

const members = {
  status: (args) => hostCall('git.status', args),
  cancelStatus: (args) => hostCall('git.cancelStatus', args),
  setStatusUpstreamRefWatch: (args) => hostCall('git.setStatusUpstreamRefWatch', args),
  submoduleStatus: (args) => hostCall('git.submoduleStatus', args),
  checkIgnored: (args) => hostCall('git.checkIgnored', args),
  atRiskLocalFiles: (args) => hostCall('git.atRiskLocalFiles', args),
  cancelAtRiskLocalFiles: (args) => hostCall('git.cancelAtRiskLocalFiles', args),
  findHugeFoldersToIgnore: (args) => hostCall('git.findHugeFoldersToIgnore', args),
  diff: (args) => hostCall('git.diff', args),
  branchCompare: (args) => hostCall('git.branchCompare', args),
  commitCompare: (args) => hostCall('git.commitCompare', args),
  upstreamStatus: (args) => hostCall('git.upstreamStatus', args),
  branchDiff: (args) => hostCall('git.branchDiff', args),
  commitDiff: (args) => hostCall('git.commitDiff', args),
  discoverCommitMessageModels: (args) => hostCall('git.discoverCommitMessageModels', args),
  mutationInFlight: (args) => hostCall('git.mutationInFlight', args),
  remoteFileUrl: (args) => hostCall('git.remoteFileUrl', args),
  remoteCommitUrl: (args) => hostCall('git.remoteCommitUrl', args),
  stage: async (args) => {
    await hostCall<null>('git.stage', args)
  },
  unstage: async (args) => {
    await hostCall<null>('git.unstage', args)
  },
  bulkStage: async (args) => {
    await hostCall<null>('git.bulkStage', args)
  },
  bulkUnstage: async (args) => {
    await hostCall<null>('git.bulkUnstage', args)
  },
  discard: async (args) => {
    await hostCall<null>('git.discard', args)
  },
  bulkDiscard: async (args) => {
    await hostCall<null>('git.bulkDiscard', args)
  },
  appendGitignore: (args) => hostCall('git.appendGitignore', args),
  resolveConflict: async (args) => {
    await hostCall<null>('git.resolveConflict', args)
  },
  commit: (args) => hostCall('git.commit', args),
  completeMerge: (args) => hostCall('git.completeMerge', args),
  generateCommitMessage: (args) => hostCall('git.generateCommitMessage', args),
  cancelGenerateCommitMessage: (args) => hostCall('git.cancelGenerateCommitMessage', args),
  generatePullRequestFields: (args) => hostCall('git.generatePullRequestFields', args),
  cancelGeneratePullRequestFields: (args) => hostCall('git.cancelGeneratePullRequestFields', args),
  abortMerge: async (args) => {
    await hostCall<null>('git.abortMerge', args)
  },
  abortRebase: async (args) => {
    await hostCall<null>('git.abortRebase', args)
  },
  continueRebase: (args) => hostCall('git.continueRebase', args),
  rebaseAutoStash: (args) => hostCall('git.rebaseAutoStash', args),
  rebaseFromBase: (args) => hostCall('git.rebaseFromBase', args),
  conflictOperation: (args) => hostCall('git.conflictOperation', args),
  fetch: async (args) => {
    await hostCall<null>('git.fetch', args)
  },
  syncFork: (args) => hostCall('git.syncFork', args),
  push: async (args) => {
    await hostCall<null>('git.push', args)
  },
  pull: async (args) => {
    await hostCall<null>('git.pull', args)
  },
  fastForward: async (args) => {
    await hostCall<null>('git.fastForward', args)
  },
  createBranch: (args) => hostCall('git.createBranch', args),
  cherryPick: (args) => hostCall('git.cherryPick', args),
  revert: (args) => hostCall('git.revert', args),
  sequencerAbort: async (args) => {
    await hostCall<null>('git.sequencerAbort', args)
  },
  sequencerContinue: (args) => hostCall('git.sequencerContinue', args),
  refs: (args) => hostCall('git.refs', args),
  history: (args) => hostCall('git.history', args),
  blame: (args) => hostCall('git.blame', args)
} satisfies Required<GitApi>

const registration: NamespaceRegistration = {
  namespace: 'git',
  members
}

export default registration
