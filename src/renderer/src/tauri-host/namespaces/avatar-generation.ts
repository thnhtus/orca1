import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type AvatarGenerationApi = PreloadApi['avatarGeneration']

const registration: NamespaceRegistration = {
  namespace: 'avatarGeneration',
  members: {
    capability: () =>
      hostCall<Awaited<ReturnType<AvatarGenerationApi['capability']>>>(
        'avatarGeneration.capability'
      ),
    generate: (args: Parameters<AvatarGenerationApi['generate']>[0]) =>
      hostCall<Awaited<ReturnType<AvatarGenerationApi['generate']>>>(
        'avatarGeneration.generate',
        args
      ),
    cancel: async (args: Parameters<AvatarGenerationApi['cancel']>[0]): Promise<void> => {
      await hostCall<null>('avatarGeneration.cancel', args)
    }
  }
}

export default registration
