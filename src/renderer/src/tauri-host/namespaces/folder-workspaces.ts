import type { PreloadApi } from '../../../../preload/api-types'
import type { FolderWorkspace } from '../../../../shared/folder-workspaces/folder-workspace-types'
import type { FolderWorkspacePathStatus } from '../../../../shared/folder-workspaces/folder-workspace-path-status'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type FolderWorkspacesApi = PreloadApi['folderWorkspaces']

type PathStatusArgs = Parameters<FolderWorkspacesApi['getPathStatus']>[0]
type CreateArgs = Parameters<FolderWorkspacesApi['create']>[0]
type UpdateArgs = Parameters<FolderWorkspacesApi['update']>[0]
type DeleteArgs = Parameters<FolderWorkspacesApi['delete']>[0]

const registration: NamespaceRegistration = {
  namespace: 'folderWorkspaces',
  members: {
    list: () => hostCall<FolderWorkspace[]>('folderWorkspaces.list'),
    getPathStatus: (args: PathStatusArgs) =>
      hostCall<FolderWorkspacePathStatus>('folderWorkspaces.getPathStatus', args),
    create: async (args: CreateArgs) => {
      // The host stores the row; setup/startup fields need the PTY daemon (D2) before they can run.
      const folderWorkspace = await hostCall<FolderWorkspace>('folderWorkspaces.create', args)
      return { folderWorkspace }
    },
    update: (args: UpdateArgs) => hostCall<FolderWorkspace | null>('folderWorkspaces.update', args),
    delete: (args: DeleteArgs) => hostCall<boolean>('folderWorkspaces.delete', args)
  },
  smoke: async () => {
    const workspaces = await hostCall<FolderWorkspace[]>('folderWorkspaces.list')
    return { folderWorkspacesCount: workspaces.length }
  }
}

export default registration
