import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type GhApi = PreloadApi['gh']

const registration: NamespaceRegistration = {
  namespace: 'gh',
  members: {
    viewer: () => hostCall<Awaited<ReturnType<GhApi['viewer']>>>('gh.viewer'),
    repoSlug: (args: Parameters<GhApi['repoSlug']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['repoSlug']>>>('gh.repoSlug', args),
    repoUpstream: (args: Parameters<GhApi['repoUpstream']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['repoUpstream']>>>('gh.repoUpstream', args),
    prForBranch: (args: Parameters<GhApi['prForBranch']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['prForBranch']>>>('gh.prForBranch', args),
    refreshPRNow: (args: Parameters<GhApi['refreshPRNow']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['refreshPRNow']>>>('gh.refreshPRNow', args),
    enqueuePRRefresh: (args: Parameters<GhApi['enqueuePRRefresh']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['enqueuePRRefresh']>>>('gh.enqueuePRRefresh', args),
    reportVisiblePRRefreshCandidates: (
      args: Parameters<GhApi['reportVisiblePRRefreshCandidates']>[0]
    ) =>
      hostCall<Awaited<ReturnType<GhApi['reportVisiblePRRefreshCandidates']>>>(
        'gh.reportVisiblePRRefreshCandidates',
        args
      ),
    onPRRefreshEvent: (callback: Parameters<GhApi['onPRRefreshEvent']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<GhApi['onPRRefreshEvent']>[0]>[0]>(
        'gh:prRefreshEvent',
        callback
      ),
    prFileContents: (args: Parameters<GhApi['prFileContents']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['prFileContents']>>>('gh.prFileContents', args),
    prChecks: (args: Parameters<GhApi['prChecks']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['prChecks']>>>('gh.prChecks', args),
    prCheckDetails: (args: Parameters<GhApi['prCheckDetails']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['prCheckDetails']>>>('gh.prCheckDetails', args),
    rerunPRChecks: (args: Parameters<GhApi['rerunPRChecks']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['rerunPRChecks']>>>('gh.rerunPRChecks', args),
    prComments: (args: Parameters<GhApi['prComments']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['prComments']>>>('gh.prComments', args),
    setPRCommentReaction: (args: Parameters<GhApi['setPRCommentReaction']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['setPRCommentReaction']>>>('gh.setPRCommentReaction', args),
    resolveReviewThread: (args: Parameters<GhApi['resolveReviewThread']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['resolveReviewThread']>>>('gh.resolveReviewThread', args),
    setPRFileViewed: (args: Parameters<GhApi['setPRFileViewed']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['setPRFileViewed']>>>('gh.setPRFileViewed', args),
    updatePRTitle: (args: Parameters<GhApi['updatePRTitle']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['updatePRTitle']>>>('gh.updatePRTitle', args),
    mergePR: (args: Parameters<GhApi['mergePR']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['mergePR']>>>('gh.mergePR', args),
    setPRAutoMerge: (args: Parameters<GhApi['setPRAutoMerge']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['setPRAutoMerge']>>>('gh.setPRAutoMerge', args),
    updatePRState: (args: Parameters<GhApi['updatePRState']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['updatePRState']>>>('gh.updatePRState', args),
    markPRReadyForReview: (args: Parameters<GhApi['markPRReadyForReview']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['markPRReadyForReview']>>>('gh.markPRReadyForReview', args),
    requestPRReviewers: (args: Parameters<GhApi['requestPRReviewers']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['requestPRReviewers']>>>('gh.requestPRReviewers', args),
    removePRReviewers: (args: Parameters<GhApi['removePRReviewers']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['removePRReviewers']>>>('gh.removePRReviewers', args),
    addPRReviewCommentReply: (args: Parameters<GhApi['addPRReviewCommentReply']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['addPRReviewCommentReply']>>>(
        'gh.addPRReviewCommentReply',
        args
      ),
    addPRReviewComment: (args: Parameters<GhApi['addPRReviewComment']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['addPRReviewComment']>>>('gh.addPRReviewComment', args),
    checkOrcaStarred: () =>
      hostCall<Awaited<ReturnType<GhApi['checkOrcaStarred']>>>('gh.checkOrcaStarred'),
    starOrca: (source: Parameters<GhApi['starOrca']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['starOrca']>>>('gh.starOrca', { source }),
    rateLimit: (args?: Parameters<GhApi['rateLimit']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['rateLimit']>>>('gh.rateLimit', args ?? {}),
    diagnoseAuth: (args?: Parameters<GhApi['diagnoseAuth']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['diagnoseAuth']>>>('gh.diagnoseAuth', args ?? {}),
    issue: (args: Parameters<GhApi['issue']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['issue']>>>('gh.issue', args),
    workItem: (args: Parameters<GhApi['workItem']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['workItem']>>>('gh.workItem', args),
    workItemByOwnerRepo: (args: Parameters<GhApi['workItemByOwnerRepo']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['workItemByOwnerRepo']>>>('gh.workItemByOwnerRepo', args),
    workItemDetails: (args: Parameters<GhApi['workItemDetails']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['workItemDetails']>>>('gh.workItemDetails', args),
    notifyWorkItemMutated: (args: Parameters<GhApi['notifyWorkItemMutated']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['notifyWorkItemMutated']>>>(
        'gh.notifyWorkItemMutated',
        args
      ),
    listIssues: (args: Parameters<GhApi['listIssues']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['listIssues']>>>('gh.listIssues', args),
    createIssue: (args: Parameters<GhApi['createIssue']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['createIssue']>>>('gh.createIssue', args),
    countWorkItems: (args: Parameters<GhApi['countWorkItems']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['countWorkItems']>>>('gh.countWorkItems', args),
    listWorkItems: (args: Parameters<GhApi['listWorkItems']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['listWorkItems']>>>('gh.listWorkItems', args),
    updateIssue: (args: Parameters<GhApi['updateIssue']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['updateIssue']>>>('gh.updateIssue', args),
    addIssueComment: (args: Parameters<GhApi['addIssueComment']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['addIssueComment']>>>('gh.addIssueComment', args),
    listLabels: (args: Parameters<GhApi['listLabels']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['listLabels']>>>('gh.listLabels', args),
    listAssignableUsers: (args: Parameters<GhApi['listAssignableUsers']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['listAssignableUsers']>>>('gh.listAssignableUsers', args),
    onWorkItemMutated: (callback: Parameters<GhApi['onWorkItemMutated']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<GhApi['onWorkItemMutated']>[0]>[0]>(
        'gh:workItemMutated',
        callback
      ),
    listAccessibleProjects: (args?: Parameters<GhApi['listAccessibleProjects']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['listAccessibleProjects']>>>(
        'gh.listAccessibleProjects',
        args ?? {}
      ),
    resolveProjectRef: (args: Parameters<GhApi['resolveProjectRef']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['resolveProjectRef']>>>('gh.resolveProjectRef', args),
    listProjectViews: (args: Parameters<GhApi['listProjectViews']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['listProjectViews']>>>('gh.listProjectViews', args),
    getProjectViewTable: (args: Parameters<GhApi['getProjectViewTable']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['getProjectViewTable']>>>('gh.getProjectViewTable', args),
    projectWorkItemDetailsBySlug: (args: Parameters<GhApi['projectWorkItemDetailsBySlug']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['projectWorkItemDetailsBySlug']>>>(
        'gh.projectWorkItemDetailsBySlug',
        args
      ),
    updateProjectItemField: (args: Parameters<GhApi['updateProjectItemField']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['updateProjectItemField']>>>(
        'gh.updateProjectItemField',
        args
      ),
    clearProjectItemField: (args: Parameters<GhApi['clearProjectItemField']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['clearProjectItemField']>>>(
        'gh.clearProjectItemField',
        args
      ),
    updateIssueBySlug: (args: Parameters<GhApi['updateIssueBySlug']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['updateIssueBySlug']>>>('gh.updateIssueBySlug', args),
    updatePullRequestBySlug: (args: Parameters<GhApi['updatePullRequestBySlug']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['updatePullRequestBySlug']>>>(
        'gh.updatePullRequestBySlug',
        args
      ),
    addIssueCommentBySlug: (args: Parameters<GhApi['addIssueCommentBySlug']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['addIssueCommentBySlug']>>>(
        'gh.addIssueCommentBySlug',
        args
      ),
    updateIssueCommentBySlug: (args: Parameters<GhApi['updateIssueCommentBySlug']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['updateIssueCommentBySlug']>>>(
        'gh.updateIssueCommentBySlug',
        args
      ),
    deleteIssueCommentBySlug: (args: Parameters<GhApi['deleteIssueCommentBySlug']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['deleteIssueCommentBySlug']>>>(
        'gh.deleteIssueCommentBySlug',
        args
      ),
    listLabelsBySlug: (args: Parameters<GhApi['listLabelsBySlug']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['listLabelsBySlug']>>>('gh.listLabelsBySlug', args),
    listAssignableUsersBySlug: (args: Parameters<GhApi['listAssignableUsersBySlug']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['listAssignableUsersBySlug']>>>(
        'gh.listAssignableUsersBySlug',
        args
      ),
    listIssueTypesBySlug: (args: Parameters<GhApi['listIssueTypesBySlug']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['listIssueTypesBySlug']>>>('gh.listIssueTypesBySlug', args),
    updateIssueTypeBySlug: (args: Parameters<GhApi['updateIssueTypeBySlug']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['updateIssueTypeBySlug']>>>(
        'gh.updateIssueTypeBySlug',
        args
      ),
    listBindableAccounts: (args: Parameters<GhApi['listBindableAccounts']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['listBindableAccounts']>>>('gh.listBindableAccounts', args),
    validateAccountBinding: (args: Parameters<GhApi['validateAccountBinding']>[0]) =>
      hostCall<Awaited<ReturnType<GhApi['validateAccountBinding']>>>(
        'gh.validateAccountBinding',
        args
      )
  }
}

export default registration
