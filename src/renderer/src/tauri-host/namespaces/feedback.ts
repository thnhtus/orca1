import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type FeedbackApi = PreloadApi['feedback']

const registration: NamespaceRegistration = {
  namespace: 'feedback',
  members: {
    submit: (args: Parameters<FeedbackApi['submit']>[0]): ReturnType<FeedbackApi['submit']> =>
      hostCall<Awaited<ReturnType<FeedbackApi['submit']>>>('feedback.submit', {
        feedback: args.feedback,
        submitAnonymously: args.submitAnonymously,
        githubLogin: args.githubLogin,
        githubEmail: args.githubEmail
      })
  }
}

export default registration
