import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type AiVaultApi = PreloadApi['aiVault']

const registration: NamespaceRegistration = {
  namespace: 'aiVault',
  members: {
    searchSessions: (
      request: Parameters<AiVaultApi['searchSessions']>[0],
      executionHostScope?: Parameters<AiVaultApi['searchSessions']>[1]
    ) =>
      hostCall<Awaited<ReturnType<AiVaultApi['searchSessions']>>>('aiVault.searchSessions', {
        request,
        executionHostScope
      }),
    searchStatus: (executionHostScope?: Parameters<AiVaultApi['searchStatus']>[0]) =>
      hostCall<Awaited<ReturnType<AiVaultApi['searchStatus']>>>('aiVault.searchStatus', {
        executionHostScope
      }),
    setSearchEnabled: (
      executionHostId: Parameters<AiVaultApi['setSearchEnabled']>[0],
      enabled: Parameters<AiVaultApi['setSearchEnabled']>[1]
    ) =>
      hostCall<Awaited<ReturnType<AiVaultApi['setSearchEnabled']>>>('aiVault.setSearchEnabled', {
        executionHostId,
        enabled
      }),
    clearSearchIndex: () =>
      hostCall<Awaited<ReturnType<AiVaultApi['clearSearchIndex']>>>('aiVault.clearSearchIndex'),
    listSessions: (args?: Parameters<AiVaultApi['listSessions']>[0]) =>
      hostCall<Awaited<ReturnType<AiVaultApi['listSessions']>>>('aiVault.listSessions', args ?? {}),
    resolveSessionTitles: (args: Parameters<AiVaultApi['resolveSessionTitles']>[0]) =>
      hostCall<Awaited<ReturnType<AiVaultApi['resolveSessionTitles']>>>(
        'aiVault.resolveSessionTitles',
        args
      ),
    cancelListSessions: (args: Parameters<AiVaultApi['cancelListSessions']>[0]) =>
      hostCall<Awaited<ReturnType<AiVaultApi['cancelListSessions']>>>(
        'aiVault.cancelListSessions',
        args
      ),
    prepareSessionResume: (args: Parameters<AiVaultApi['prepareSessionResume']>[0]) =>
      hostCall<Awaited<ReturnType<AiVaultApi['prepareSessionResume']>>>(
        'aiVault.prepareSessionResume',
        args
      ),
    prepareSessionHandoff: (args: Parameters<AiVaultApi['prepareSessionHandoff']>[0]) =>
      hostCall<Awaited<ReturnType<AiVaultApi['prepareSessionHandoff']>>>(
        'aiVault.prepareSessionHandoff',
        args
      ),
    listSubagentSessions: (args: Parameters<AiVaultApi['listSubagentSessions']>[0]) =>
      hostCall<Awaited<ReturnType<AiVaultApi['listSubagentSessions']>>>(
        'aiVault.listSubagentSessions',
        args
      ),
    getFirstUserPrompt: (args: Parameters<AiVaultApi['getFirstUserPrompt']>[0]) =>
      hostCall<Awaited<ReturnType<AiVaultApi['getFirstUserPrompt']>>>(
        'aiVault.getFirstUserPrompt',
        args
      ),
    deleteSession: (args: Parameters<AiVaultApi['deleteSession']>[0]) =>
      hostCall<Awaited<ReturnType<AiVaultApi['deleteSession']>>>('aiVault.deleteSession', args),
    onWindowFocused: (callback: Parameters<AiVaultApi['onWindowFocused']>[0]): (() => void) =>
      hostSubscribe<void>('aiVault:windowFocused', callback),
    getScanProgress: (scanKey: Parameters<AiVaultApi['getScanProgress']>[0]) =>
      hostCall<Awaited<ReturnType<AiVaultApi['getScanProgress']>>>('aiVault.getScanProgress', {
        scanKey
      }),
    onScanProgress: (callback: Parameters<AiVaultApi['onScanProgress']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<AiVaultApi['onScanProgress']>[0]>[0]>(
        'aiVault:scanProgress',
        callback
      )
  }
}

export default registration
