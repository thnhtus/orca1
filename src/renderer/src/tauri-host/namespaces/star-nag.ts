import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type StarNagApi = PreloadApi['starNag']

const registration: NamespaceRegistration = {
  namespace: 'starNag',
  members: {
    onShow: (callback: Parameters<StarNagApi['onShow']>[0]) =>
      hostSubscribe('starNag:show', callback),
    onHide: (callback: Parameters<StarNagApi['onHide']>[0]) =>
      hostSubscribe('starNag:hide', callback),
    dismiss: (): Promise<void> => hostCall<void>('starNag.dismiss'),
    later: (): Promise<void> => hostCall<void>('starNag.later'),
    complete: (): Promise<void> => hostCall<void>('starNag.complete'),
    disable: (): Promise<void> => hostCall<void>('starNag.disable'),
    openWeb: (): Promise<void> => hostCall<void>('starNag.openWeb'),
    starOrca: (): Promise<boolean> => hostCall<boolean>('starNag.starOrca'),
    forceShow: (): Promise<void> => hostCall<void>('starNag.forceShow'),
    agentValueMoment: (): ReturnType<StarNagApi['agentValueMoment']> =>
      hostCall<Awaited<ReturnType<StarNagApi['agentValueMoment']>>>('starNag.agentValueMoment'),
    showAgentValueMoment: (): Promise<void> => hostCall<void>('starNag.showAgentValueMoment'),
    onboardingCompleted: (): Promise<void> => hostCall<void>('starNag.onboardingCompleted')
  }
}

export default registration
