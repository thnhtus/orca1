import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type ProjectsApi = PreloadApi['projects']

const registration: NamespaceRegistration = {
  namespace: 'projects',
  members: {
    list: (): ReturnType<ProjectsApi['list']> =>
      hostCall<Awaited<ReturnType<ProjectsApi['list']>>>('projects.list'),
    update: (args: Parameters<ProjectsApi['update']>[0]): ReturnType<ProjectsApi['update']> =>
      hostCall<Awaited<ReturnType<ProjectsApi['update']>>>('projects.update', args),
    listHostSetups: () =>
      hostCall<Awaited<ReturnType<ProjectsApi['listHostSetups']>>>('projects.listHostSetups'),
    createHostSetup: (args: Parameters<ProjectsApi['createHostSetup']>[0]) =>
      hostCall<Awaited<ReturnType<ProjectsApi['createHostSetup']>>>(
        'projects.createHostSetup',
        args
      ),
    setupExistingFolder: (args: Parameters<ProjectsApi['setupExistingFolder']>[0]) =>
      hostCall<Awaited<ReturnType<ProjectsApi['setupExistingFolder']>>>(
        'projects.setupExistingFolder',
        args
      ),
    updateHostSetup: (args: Parameters<ProjectsApi['updateHostSetup']>[0]) =>
      hostCall<Awaited<ReturnType<ProjectsApi['updateHostSetup']>>>(
        'projects.updateHostSetup',
        args
      ),
    deleteHostSetup: (args: Parameters<ProjectsApi['deleteHostSetup']>[0]) =>
      hostCall<Awaited<ReturnType<ProjectsApi['deleteHostSetup']>>>(
        'projects.deleteHostSetup',
        args
      )
  },
  smoke: async () => {
    const projects = await hostCall<Awaited<ReturnType<ProjectsApi['list']>>>('projects.list')
    return { projectsCount: projects.length }
  }
}

export default registration
