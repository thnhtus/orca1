import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type WslDriveUncApi = PreloadApi['wslDriveUnc']

const registration: NamespaceRegistration = {
  namespace: 'wslDriveUnc',
  members: {
    convert: (
      request: Parameters<WslDriveUncApi['convert']>[0]
    ): ReturnType<WslDriveUncApi['convert']> =>
      hostCall<Awaited<ReturnType<WslDriveUncApi['convert']>>>('wslDriveUnc.convert', request),
    listPendingRendererRewrites: (): ReturnType<WslDriveUncApi['listPendingRendererRewrites']> =>
      hostCall<Awaited<ReturnType<WslDriveUncApi['listPendingRendererRewrites']>>>(
        'wslDriveUnc.listPendingRendererRewrites'
      ),
    recordStoreRewritten: (
      request: Parameters<WslDriveUncApi['recordStoreRewritten']>[0]
    ): ReturnType<WslDriveUncApi['recordStoreRewritten']> =>
      hostCall<Awaited<ReturnType<WslDriveUncApi['recordStoreRewritten']>>>(
        'wslDriveUnc.recordStoreRewritten',
        request
      )
  },
  smoke: async () => {
    const pending = await hostCall<
      Awaited<ReturnType<WslDriveUncApi['listPendingRendererRewrites']>>
    >('wslDriveUnc.listPendingRendererRewrites')
    return { wslDriveUncPendingCount: pending.length }
  }
}

export default registration
