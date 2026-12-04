import type { PreloadApi } from '../../../../preload/api-types'
import type {
  ListDetectedWorktreesArgs,
  LegacyDetectedWorktreeRequest,
  HostQualifiedDetectedWorktreeResult
} from '../../../../shared/worktree/catalog/detected-worktree-provider-contract'
import type { DetectedWorktreeListResult } from '../../../../shared/worktree/types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type WorktreeApi = PreloadApi['worktrees']

function listDetected(
  args: ListDetectedWorktreesArgs
): Promise<HostQualifiedDetectedWorktreeResult | DetectedWorktreeListResult>
function listDetected(args: LegacyDetectedWorktreeRequest): Promise<DetectedWorktreeListResult>
function listDetected(
  args: ListDetectedWorktreesArgs | LegacyDetectedWorktreeRequest
): Promise<unknown> {
  return hostCall('worktrees.listDetected', args)
}

const members = {
  listRetiredNames: (args) => hostCall('worktrees.listRetiredNames', args),
  listDetected,
  listKnownForExecutionHost: (args) => hostCall('worktrees.listKnownForExecutionHost', args),
  forgetRemovedForExecutionHost: (args) =>
    hostCall('worktrees.forgetRemovedForExecutionHost', args),
  cancelListDetected: async (args) => {
    await hostCall<null>('worktrees.cancelListDetected', args)
  },
  scanStartingWslDistro: async (args) => {
    await hostCall<null>('worktrees.scanStartingWslDistro', args)
  },
  create: (args) => hostCall('worktrees.create', args),
  adoptProvisionedRoot: (args) => hostCall('worktrees.adoptProvisionedRoot', args),
  runApprovedSetup: (args) => hostCall('worktrees.runApprovedSetup', args),
  onCreateProgress: (callback) => hostSubscribe('worktrees:createProgress', callback),
  prefetchCreateBase: async (args) => {
    await hostCall<null>('worktrees.prefetchCreateBase', args)
  },
  resolvePrBase: (args) => hostCall('worktrees.resolvePrBase', args),
  resolveMrBase: (args) => hostCall('worktrees.resolveMrBase', args),
  previewNestedRemoval: (args) => hostCall('worktrees.previewNestedRemoval', args),
  sleep: (request) => hostCall('worktrees.sleep', request),
  sleepReopened: async (worktreeId) => {
    await hostCall<null>('worktrees.sleepReopened', { worktreeId })
  },
  resumeSleptPane: (pane, automatic) => hostCall('worktrees.resumeSleptPane', { pane, automatic }),
  retireStrandedSleepRecord: async (args) => {
    await hostCall<null>('worktrees.retireStrandedSleepRecord', args)
  },
  remove: (args) => hostCall('worktrees.remove', args),
  forgetLocal: (args) => hostCall('worktrees.forgetLocal', args),
  forceDeletePreservedBranch: (args) => hostCall('worktrees.forceDeletePreservedBranch', args),
  updateMeta: (args) => hostCall('worktrees.updateMeta', args),
  listLineage: () => hostCall('worktrees.listLineage'),
  updateLineage: (args) => hostCall('worktrees.updateLineage', args),
  persistSortOrder: async (args) => {
    await hostCall<null>('worktrees.persistSortOrder', args)
  },
  getBranchRenameFailureOutput: (args) => hostCall('worktrees.getBranchRenameFailureOutput', args),
  getBranchAutoRenameRetryAvailability: (args) =>
    hostCall('worktrees.getBranchAutoRenameRetryAvailability', args),
  retryBranchAutoRename: (args) => hostCall('worktrees.retryBranchAutoRename', args),
  dismissBranchAutoRename: (args) => hostCall('worktrees.dismissBranchAutoRename', args),
  waitBranchAutoRenameAttempt: (args) => hostCall('worktrees.waitBranchAutoRenameAttempt', args),
  onBranchAutoRenameAttempt: (callback) =>
    hostSubscribe('worktrees:branchAutoRenameAttempt', callback),
  onChanged: (callback) => hostSubscribe('worktrees:changed', callback),
  onGitStatusMetadataChanged: (callback) =>
    hostSubscribe('worktrees:gitStatusMetadataChanged', callback),
  onHeadIdentitiesChanged: (callback) => hostSubscribe('worktrees:headIdentitiesChanged', callback),
  onMetadataSet: (callback) => hostSubscribe('worktrees:metadataSet', callback),
  onBaseStatus: (callback) => hostSubscribe('worktrees:baseStatus', callback),
  onRemoteBranchConflict: (callback) => hostSubscribe('worktrees:remoteBranchConflict', callback)
} satisfies Required<WorktreeApi>

const registration: NamespaceRegistration = {
  namespace: 'worktrees',
  members,
  smoke: async () => {
    const lineage = await members.listLineage()
    return { worktreesLineageLoaded: typeof lineage.installationId === 'string' }
  }
}

export default registration
