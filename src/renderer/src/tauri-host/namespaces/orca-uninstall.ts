import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type OrcaUninstallApi = PreloadApi['orcaUninstall']

const registration: NamespaceRegistration = {
  namespace: 'orcaUninstall',
  members: {
    getPlan: () =>
      hostCall<Awaited<ReturnType<OrcaUninstallApi['getPlan']>>>('orcaUninstall.getPlan'),
    runStep: (args: Parameters<OrcaUninstallApi['runStep']>[0]) =>
      hostCall<Awaited<ReturnType<OrcaUninstallApi['runStep']>>>('orcaUninstall.runStep', args),
    finish: async (action: Parameters<OrcaUninstallApi['finish']>[0]): Promise<void> => {
      await hostCall<null>('orcaUninstall.finish', { action })
    }
  }
}

export default registration
