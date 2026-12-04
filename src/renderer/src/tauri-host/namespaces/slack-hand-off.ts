import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type SlackHandOffApi = PreloadApi['slackHandOff']

const registration: NamespaceRegistration = {
  namespace: 'slackHandOff',
  members: {
    redeem: (args: Parameters<SlackHandOffApi['redeem']>[0]) =>
      hostCall<Awaited<ReturnType<SlackHandOffApi['redeem']>>>('slackHandOff.redeem', args)
  }
}

export default registration
