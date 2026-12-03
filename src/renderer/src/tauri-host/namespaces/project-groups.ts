import type { PreloadApi } from '../../../../preload/api-types'
import type { Repo } from '../../../../shared/repository/repo-types'
import type { ProjectGroup } from '../../../../shared/project/groups/project-group-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type ProjectGroupsApi = PreloadApi['projectGroups']

type CreateArgs = Parameters<ProjectGroupsApi['create']>[0]
type UpdateArgs = Parameters<ProjectGroupsApi['update']>[0]
type UpdateManyArgs = Parameters<ProjectGroupsApi['updateMany']>[0]
type DeleteArgs = Parameters<ProjectGroupsApi['delete']>[0]
type MoveProjectArgs = Parameters<ProjectGroupsApi['moveProject']>[0]

const registration: NamespaceRegistration = {
  namespace: 'projectGroups',
  members: {
    list: () => hostCall<ProjectGroup[]>('projectGroups.list'),
    create: (args: CreateArgs) => hostCall<ProjectGroup>('projectGroups.create', args),
    update: (args: UpdateArgs) => hostCall<ProjectGroup | null>('projectGroups.update', args),
    updateMany: (args: UpdateManyArgs) =>
      hostCall<ProjectGroup[] | null>('projectGroups.updateMany', args),
    delete: (args: DeleteArgs) => hostCall<boolean>('projectGroups.delete', args),
    moveProject: (args: MoveProjectArgs) => hostCall<Repo | null>('projectGroups.moveProject', args)
  },
  smoke: async () => {
    const groups = await hostCall<ProjectGroup[]>('projectGroups.list')
    return { projectGroupsCount: groups.length }
  }
}

export default registration
