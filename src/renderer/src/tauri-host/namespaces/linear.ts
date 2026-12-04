import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type LinearApi = PreloadApi['linear']

const registration: NamespaceRegistration = {
  namespace: 'linear',
  members: {
    onLinkedIssueUpdated: (
      callback: Parameters<NonNullable<LinearApi['onLinkedIssueUpdated']>>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<NonNullable<LinearApi['onLinkedIssueUpdated']>>[0]>[0]>(
        'linear:linkedIssueUpdated',
        callback
      ),
    connect: (args: Parameters<LinearApi['connect']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['connect']>>>('linear.connect', args),
    disconnect: (args?: Parameters<LinearApi['disconnect']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['disconnect']>>>('linear.disconnect', args ?? {}),
    selectWorkspace: (args: Parameters<LinearApi['selectWorkspace']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['selectWorkspace']>>>('linear.selectWorkspace', args),
    status: () => hostCall<Awaited<ReturnType<LinearApi['status']>>>('linear.status'),
    testConnection: (args?: Parameters<LinearApi['testConnection']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['testConnection']>>>(
        'linear.testConnection',
        args ?? {}
      ),
    searchIssues: (args: Parameters<LinearApi['searchIssues']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['searchIssues']>>>('linear.searchIssues', args),
    listIssues: (args?: Parameters<LinearApi['listIssues']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['listIssues']>>>('linear.listIssues', args ?? {}),
    createIssue: (args: Parameters<LinearApi['createIssue']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['createIssue']>>>('linear.createIssue', args),
    getIssue: (args: Parameters<LinearApi['getIssue']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['getIssue']>>>('linear.getIssue', args),
    updateIssue: (args: Parameters<LinearApi['updateIssue']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['updateIssue']>>>('linear.updateIssue', args),
    addIssueComment: (args: Parameters<LinearApi['addIssueComment']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['addIssueComment']>>>('linear.addIssueComment', args),
    issueComments: (args: Parameters<LinearApi['issueComments']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['issueComments']>>>('linear.issueComments', args),
    listTeams: (args?: Parameters<LinearApi['listTeams']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['listTeams']>>>('linear.listTeams', args ?? {}),
    listProjects: (args?: Parameters<LinearApi['listProjects']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['listProjects']>>>('linear.listProjects', args ?? {}),
    createProject: (args: Parameters<LinearApi['createProject']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['createProject']>>>('linear.createProject', args),
    getProject: (args: Parameters<LinearApi['getProject']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['getProject']>>>('linear.getProject', args),
    listProjectIssues: (args: Parameters<LinearApi['listProjectIssues']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['listProjectIssues']>>>(
        'linear.listProjectIssues',
        args
      ),
    listCustomViews: (args: Parameters<LinearApi['listCustomViews']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['listCustomViews']>>>('linear.listCustomViews', args),
    getCustomView: (args: Parameters<LinearApi['getCustomView']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['getCustomView']>>>('linear.getCustomView', args),
    listCustomViewIssues: (args: Parameters<LinearApi['listCustomViewIssues']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['listCustomViewIssues']>>>(
        'linear.listCustomViewIssues',
        args
      ),
    listCustomViewProjects: (args: Parameters<LinearApi['listCustomViewProjects']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['listCustomViewProjects']>>>(
        'linear.listCustomViewProjects',
        args
      ),
    teamStates: (args: Parameters<LinearApi['teamStates']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['teamStates']>>>('linear.teamStates', args),
    teamLabels: (args: Parameters<LinearApi['teamLabels']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['teamLabels']>>>('linear.teamLabels', args),
    teamMembers: (args: Parameters<LinearApi['teamMembers']>[0]) =>
      hostCall<Awaited<ReturnType<LinearApi['teamMembers']>>>('linear.teamMembers', args)
  }
}

export default registration
