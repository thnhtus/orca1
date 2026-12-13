import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type AutomationsApi = PreloadApi['automations']

const registration: NamespaceRegistration = {
  namespace: 'automations',
  members: {
    listExternalManagerForOwner: (
      request: Parameters<AutomationsApi['listExternalManagerForOwner']>[0]
    ) =>
      hostCall<Awaited<ReturnType<AutomationsApi['listExternalManagerForOwner']>>>(
        'automations.listExternalManagerForOwner',
        request
      ),
    runExternalActionForOwner: (
      request: Parameters<AutomationsApi['runExternalActionForOwner']>[0]
    ) =>
      hostCall<Awaited<ReturnType<AutomationsApi['runExternalActionForOwner']>>>(
        'automations.runExternalActionForOwner',
        request
      ),
    retainExternalScopes: (request: Parameters<AutomationsApi['retainExternalScopes']>[0]) =>
      hostCall<Awaited<ReturnType<AutomationsApi['retainExternalScopes']>>>(
        'automations.retainExternalScopes',
        request
      ),
    snapshotWorkspaceName: (args: Parameters<AutomationsApi['snapshotWorkspaceName']>[0]) =>
      hostCall<Awaited<ReturnType<AutomationsApi['snapshotWorkspaceName']>>>(
        'automations.snapshotWorkspaceName',
        args
      ),
    onChanged: (callback: Parameters<AutomationsApi['onChanged']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<AutomationsApi['onChanged']>[0]>[0]>(
        'automations:changed',
        callback
      )
  }
}

export default registration
