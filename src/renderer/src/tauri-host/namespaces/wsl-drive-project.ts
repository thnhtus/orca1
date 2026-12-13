import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type WslDriveProjectApi = PreloadApi['wslDriveProject']

const registration: NamespaceRegistration = {
  namespace: 'wslDriveProject',
  members: {
    preview: (projectId: string): ReturnType<WslDriveProjectApi['preview']> =>
      hostCall<Awaited<ReturnType<WslDriveProjectApi['preview']>>>('wslDriveProject.preview', {
        projectId
      }),
    convert: (
      request: Parameters<WslDriveProjectApi['convert']>[0]
    ): ReturnType<WslDriveProjectApi['convert']> =>
      hostCall<Awaited<ReturnType<WslDriveProjectApi['convert']>>>(
        'wslDriveProject.convert',
        request
      )
  },
  smoke: async () => {
    const preview = await hostCall<Awaited<ReturnType<WslDriveProjectApi['preview']>>>(
      'wslDriveProject.preview',
      { projectId: 'smoke-test' }
    )
    return { wslDriveProjectBlockers: preview.blockers.length }
  }
}

export default registration
