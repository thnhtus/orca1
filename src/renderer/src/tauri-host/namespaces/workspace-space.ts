import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type CachedAnalysis = Awaited<ReturnType<PreloadApi['workspaceSpace']['getCachedAnalysis']>>

const registration: NamespaceRegistration = {
  namespace: 'workspaceSpace',
  members: {
    getCachedAnalysis: (): Promise<CachedAnalysis> =>
      hostCall<CachedAnalysis>('workspaceSpace.getCachedAnalysis')
  },
  smoke: async () => {
    const analysis = await hostCall<CachedAnalysis>('workspaceSpace.getCachedAnalysis')
    return { workspaceSpaceCachedAnalysis: analysis === null ? 'empty' : 'cached' }
  }
}

export default registration
