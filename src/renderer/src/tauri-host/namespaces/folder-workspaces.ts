import type { FolderWorkspace } from '../../../../shared/folder-workspaces/folder-workspace-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'folderWorkspaces',
  members: {
    list: () => hostCall<FolderWorkspace[]>('folderWorkspaces.list')
  },
  smoke: async () => {
    const workspaces = await hostCall<FolderWorkspace[]>('folderWorkspaces.list')
    return { folderWorkspacesCount: workspaces.length }
  }
}

export default registration
