import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type CliApi = PreloadApi['cli']

const registration: NamespaceRegistration = {
  namespace: 'cli',
  members: {
    getInstallStatus: () =>
      hostCall<Awaited<ReturnType<CliApi['getInstallStatus']>>>('cli.getInstallStatus'),
    install: () => hostCall<Awaited<ReturnType<CliApi['install']>>>('cli.install'),
    remove: () => hostCall<Awaited<ReturnType<CliApi['remove']>>>('cli.remove'),
    getWslInstallStatus: (args?: Parameters<CliApi['getWslInstallStatus']>[0]) =>
      hostCall<Awaited<ReturnType<CliApi['getWslInstallStatus']>>>(
        'cli.getWslInstallStatus',
        args ?? {}
      ),
    installWsl: (args?: Parameters<CliApi['installWsl']>[0]) =>
      hostCall<Awaited<ReturnType<CliApi['installWsl']>>>('cli.installWsl', args ?? {}),
    removeWsl: (args?: Parameters<CliApi['removeWsl']>[0]) =>
      hostCall<Awaited<ReturnType<CliApi['removeWsl']>>>('cli.removeWsl', args ?? {})
  }
}

export default registration
