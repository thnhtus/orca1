import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type BitbucketApi = PreloadApi['bitbucket']

const registration: NamespaceRegistration = {
  namespace: 'bitbucket',
  members: {
    connect: (args: Parameters<BitbucketApi['connect']>[0]) =>
      hostCall<Awaited<ReturnType<BitbucketApi['connect']>>>('bitbucket.connect', args),
    disconnect: async (): Promise<void> => {
      await hostCall<null>('bitbucket.disconnect')
    },
    status: () => hostCall<Awaited<ReturnType<BitbucketApi['status']>>>('bitbucket.status')
  }
}

export default registration
