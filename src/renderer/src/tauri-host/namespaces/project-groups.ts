import type { ProjectGroup } from '../../../../shared/project/groups/project-group-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'projectGroups',
  members: {
    list: () => hostCall<ProjectGroup[]>('projectGroups.list')
  },
  smoke: async () => {
    const groups = await hostCall<ProjectGroup[]>('projectGroups.list')
    return { projectGroupsCount: groups.length }
  }
}

export default registration
