import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type WorkspacePortsApi = PreloadApi['workspacePorts']

const registration: NamespaceRegistration = {
  namespace: 'workspacePorts',
  members: {
    scan: (args: Parameters<WorkspacePortsApi['scan']>[0]) =>
      hostCall<Awaited<ReturnType<WorkspacePortsApi['scan']>>>('workspacePorts.scan', args),
    kill: (args: Parameters<WorkspacePortsApi['kill']>[0]) =>
      hostCall<Awaited<ReturnType<WorkspacePortsApi['kill']>>>('workspacePorts.kill', args),
    probePage: (args: Parameters<WorkspacePortsApi['probePage']>[0]) =>
      hostCall<Awaited<ReturnType<WorkspacePortsApi['probePage']>>>(
        'workspacePorts.probePage',
        args
      ),
    onAdvertisedUrlChanged: (
      callback: Parameters<WorkspacePortsApi['onAdvertisedUrlChanged']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<WorkspacePortsApi['onAdvertisedUrlChanged']>[0]>[0]>(
        'workspacePorts:advertised-url-changed',
        callback
      )
  }
}

export default registration
