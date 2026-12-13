import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type JiraApi = PreloadApi['jira']

const registration: NamespaceRegistration = {
  namespace: 'jira',
  members: {
    connect: (args: Parameters<JiraApi['connect']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['connect']>>>('jira.connect', args),
    disconnect: (args?: Parameters<JiraApi['disconnect']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['disconnect']>>>('jira.disconnect', args ?? {}),
    selectSite: (args: Parameters<JiraApi['selectSite']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['selectSite']>>>('jira.selectSite', args),
    status: () => hostCall<Awaited<ReturnType<JiraApi['status']>>>('jira.status'),
    readStatus: () => hostCall<Awaited<ReturnType<JiraApi['readStatus']>>>('jira.readStatus'),
    testConnection: (args?: Parameters<JiraApi['testConnection']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['testConnection']>>>('jira.testConnection', args ?? {}),
    searchIssues: (args: Parameters<JiraApi['searchIssues']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['searchIssues']>>>('jira.searchIssues', args),
    cancelSearchIssues: (args: Parameters<JiraApi['cancelSearchIssues']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['cancelSearchIssues']>>>('jira.cancelSearchIssues', args),
    listIssues: (args?: Parameters<JiraApi['listIssues']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['listIssues']>>>('jira.listIssues', args ?? {}),
    getIssue: (args: Parameters<JiraApi['getIssue']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['getIssue']>>>('jira.getIssue', args),
    lookupIssueSummary: (args: Parameters<JiraApi['lookupIssueSummary']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['lookupIssueSummary']>>>('jira.lookupIssueSummary', args),
    cancelIssueSummary: (args: Parameters<JiraApi['cancelIssueSummary']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['cancelIssueSummary']>>>('jira.cancelIssueSummary', args),
    createIssue: (args: Parameters<JiraApi['createIssue']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['createIssue']>>>('jira.createIssue', args),
    generateIssueSummary: (args: Parameters<JiraApi['generateIssueSummary']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['generateIssueSummary']>>>(
        'jira.generateIssueSummary',
        args
      ),
    cancelGenerateIssueSummary: (args: Parameters<JiraApi['cancelGenerateIssueSummary']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['cancelGenerateIssueSummary']>>>(
        'jira.cancelGenerateIssueSummary',
        args
      ),
    updateIssue: (args: Parameters<JiraApi['updateIssue']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['updateIssue']>>>('jira.updateIssue', args),
    addIssueComment: (args: Parameters<JiraApi['addIssueComment']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['addIssueComment']>>>('jira.addIssueComment', args),
    issueComments: (args: Parameters<JiraApi['issueComments']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['issueComments']>>>('jira.issueComments', args),
    listProjects: (args?: Parameters<JiraApi['listProjects']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['listProjects']>>>('jira.listProjects', args ?? {}),
    listFavouriteFilters: (args: Parameters<JiraApi['listFavouriteFilters']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['listFavouriteFilters']>>>(
        'jira.listFavouriteFilters',
        args
      ),
    listIssueTypes: (args: Parameters<JiraApi['listIssueTypes']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['listIssueTypes']>>>('jira.listIssueTypes', args),
    listCreateFields: (args: Parameters<JiraApi['listCreateFields']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['listCreateFields']>>>('jira.listCreateFields', args),
    listPriorities: (args?: Parameters<JiraApi['listPriorities']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['listPriorities']>>>('jira.listPriorities', args ?? {}),
    listAssignableUsers: (args: Parameters<JiraApi['listAssignableUsers']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['listAssignableUsers']>>>(
        'jira.listAssignableUsers',
        args
      ),
    listAssignableUsersForProject: (
      args: Parameters<JiraApi['listAssignableUsersForProject']>[0]
    ) =>
      hostCall<Awaited<ReturnType<JiraApi['listAssignableUsersForProject']>>>(
        'jira.listAssignableUsersForProject',
        args
      ),
    searchUsers: (args?: Parameters<JiraApi['searchUsers']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['searchUsers']>>>('jira.searchUsers', args ?? {}),
    listTransitions: (args: Parameters<JiraApi['listTransitions']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['listTransitions']>>>('jira.listTransitions', args),
    getProjectStatusOrder: (args: Parameters<JiraApi['getProjectStatusOrder']>[0]) =>
      hostCall<Awaited<ReturnType<JiraApi['getProjectStatusOrder']>>>(
        'jira.getProjectStatusOrder',
        args
      )
  }
}

export default registration
