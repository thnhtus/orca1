import type { GitConflictOperation } from '../../../../shared/git/status/git-status-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'git',
  members: {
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
