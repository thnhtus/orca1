import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type HostedReviewApi = PreloadApi['hostedReview']

function forBranch(
  args: Parameters<HostedReviewApi['forBranch']>[0] & { reportReadOutcome?: false }
): Promise<Awaited<ReturnType<HostedReviewApi['forBranch']>>>
function forBranch(
  args: Parameters<HostedReviewApi['forBranch']>[0]
): Promise<Awaited<ReturnType<HostedReviewApi['forBranch']>>>
function forBranch(args: Parameters<HostedReviewApi['forBranch']>[0]) {
  return hostCall<Awaited<ReturnType<HostedReviewApi['forBranch']>>>('hostedReview.forBranch', args)
}

const registration: NamespaceRegistration = {
  namespace: 'hostedReview',
  members: {
    forBranch,
    getCreationEligibility: (args: Parameters<HostedReviewApi['getCreationEligibility']>[0]) =>
      hostCall<Awaited<ReturnType<HostedReviewApi['getCreationEligibility']>>>(
        'hostedReview.getCreationEligibility',
        args
      ),
    create: (args: Parameters<HostedReviewApi['create']>[0]) =>
      hostCall<Awaited<ReturnType<HostedReviewApi['create']>>>('hostedReview.create', args),
    createStacked: (args: Parameters<HostedReviewApi['createStacked']>[0]) =>
      hostCall<Awaited<ReturnType<HostedReviewApi['createStacked']>>>(
        'hostedReview.createStacked',
        args
      )
  }
}

export default registration
