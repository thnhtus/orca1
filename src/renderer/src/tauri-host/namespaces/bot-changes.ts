import type { PreloadApi } from '../../../../preload/api-types'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type BotChangesApi = PreloadApi['botChanges']

const registration: NamespaceRegistration = {
  namespace: 'botChanges',
  members: {
    onChanged: (callback: Parameters<BotChangesApi['onChanged']>[0]) =>
      hostSubscribe('botChanges:changed', callback)
  }
}

export default registration
