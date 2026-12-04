import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type AgentAwakeApi = PreloadApi['agentAwake']

const registration: NamespaceRegistration = {
  namespace: 'agentAwake',
  members: {
    getStatus: (): ReturnType<AgentAwakeApi['getStatus']> =>
      hostCall<Awaited<ReturnType<AgentAwakeApi['getStatus']>>>('agentAwake.getStatus'),
    onChanged: (callback: Parameters<AgentAwakeApi['onChanged']>[0]) =>
      hostSubscribe('agentAwake:changed', callback)
  },
  smoke: async () => {
    const status =
      await hostCall<Awaited<ReturnType<AgentAwakeApi['getStatus']>>>('agentAwake.getStatus')
    return { agentAwakeMode: status.mode }
  }
}

export default registration
