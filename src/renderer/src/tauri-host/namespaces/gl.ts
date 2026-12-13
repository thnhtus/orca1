import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type GlApi = PreloadApi['gl']

const registration: NamespaceRegistration = {
  namespace: 'gl',
  members: {
    viewer: () => hostCall<Awaited<ReturnType<GlApi['viewer']>>>('gl.viewer'),
    diagnoseAuth: () => hostCall<Awaited<ReturnType<GlApi['diagnoseAuth']>>>('gl.diagnoseAuth'),
    rateLimit: (args?: Parameters<GlApi['rateLimit']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['rateLimit']>>>('gl.rateLimit', args ?? {}),
    projectSlug: (args: Parameters<GlApi['projectSlug']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['projectSlug']>>>('gl.projectSlug', args),
    mrForBranch: (args: Parameters<GlApi['mrForBranch']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['mrForBranch']>>>('gl.mrForBranch', args),
    mr: (args: Parameters<GlApi['mr']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['mr']>>>('gl.mr', args),
    listMRs: (args: Parameters<GlApi['listMRs']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['listMRs']>>>('gl.listMRs', args),
    listWorkItems: (args: Parameters<GlApi['listWorkItems']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['listWorkItems']>>>('gl.listWorkItems', args),
    issue: (args: Parameters<GlApi['issue']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['issue']>>>('gl.issue', args),
    listIssues: (args: Parameters<GlApi['listIssues']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['listIssues']>>>('gl.listIssues', args),
    createIssue: (args: Parameters<GlApi['createIssue']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['createIssue']>>>('gl.createIssue', args),
    updateIssue: (args: Parameters<GlApi['updateIssue']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['updateIssue']>>>('gl.updateIssue', args),
    addIssueComment: (args: Parameters<GlApi['addIssueComment']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['addIssueComment']>>>('gl.addIssueComment', args),
    listLabels: (args: Parameters<GlApi['listLabels']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['listLabels']>>>('gl.listLabels', args),
    listAssignableUsers: (args: Parameters<GlApi['listAssignableUsers']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['listAssignableUsers']>>>('gl.listAssignableUsers', args),
    todos: (args: Parameters<GlApi['todos']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['todos']>>>('gl.todos', args),
    workItemDetails: (args: Parameters<GlApi['workItemDetails']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['workItemDetails']>>>('gl.workItemDetails', args),
    closeMR: (args: Parameters<GlApi['closeMR']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['closeMR']>>>('gl.closeMR', args),
    reopenMR: (args: Parameters<GlApi['reopenMR']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['reopenMR']>>>('gl.reopenMR', args),
    mergeMR: (args: Parameters<GlApi['mergeMR']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['mergeMR']>>>('gl.mergeMR', args),
    updateMR: (args: Parameters<GlApi['updateMR']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['updateMR']>>>('gl.updateMR', args),
    updateMRReviewers: (args: Parameters<GlApi['updateMRReviewers']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['updateMRReviewers']>>>('gl.updateMRReviewers', args),
    addMRComment: (args: Parameters<GlApi['addMRComment']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['addMRComment']>>>('gl.addMRComment', args),
    addMRInlineComment: (args: Parameters<GlApi['addMRInlineComment']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['addMRInlineComment']>>>('gl.addMRInlineComment', args),
    resolveMRDiscussion: (args: Parameters<GlApi['resolveMRDiscussion']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['resolveMRDiscussion']>>>('gl.resolveMRDiscussion', args),
    jobTrace: (args: Parameters<GlApi['jobTrace']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['jobTrace']>>>('gl.jobTrace', args),
    retryJob: (args: Parameters<GlApi['retryJob']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['retryJob']>>>('gl.retryJob', args),
    workItemByPath: (args: Parameters<GlApi['workItemByPath']>[0]) =>
      hostCall<Awaited<ReturnType<GlApi['workItemByPath']>>>('gl.workItemByPath', args)
  }
}

export default registration
