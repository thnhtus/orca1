import type { Repo } from '../../../../shared/repository/repo-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'repos',
  members: {
    list: () => hostCall<Repo[]>('repos.list'),
    onChanged: (callback: () => void) => hostSubscribe('repos:changed', callback)
  },
  smoke: async () => {
    const repos = await hostCall<Repo[]>('repos.list')
    return { reposCount: repos.length }
  }
}

export default registration
