import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type CodexAccountsApi = PreloadApi['codexAccounts']

const registration: NamespaceRegistration = {
  namespace: 'codexAccounts',
  members: {
    list: () => hostCall<Awaited<ReturnType<CodexAccountsApi['list']>>>('codexAccounts.list'),
    add: (args?: Parameters<CodexAccountsApi['add']>[0]) =>
      hostCall<Awaited<ReturnType<CodexAccountsApi['add']>>>('codexAccounts.add', args ?? {}),
    cancelPendingLogin: () =>
      hostCall<Awaited<ReturnType<CodexAccountsApi['cancelPendingLogin']>>>(
        'codexAccounts.cancelPendingLogin'
      ),
    getPendingLoginUrl: () =>
      hostCall<Awaited<ReturnType<CodexAccountsApi['getPendingLoginUrl']>>>(
        'codexAccounts.getPendingLoginUrl'
      ),
    onPendingLoginUrlChanged: (
      callback: Parameters<CodexAccountsApi['onPendingLoginUrlChanged']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<CodexAccountsApi['onPendingLoginUrlChanged']>[0]>[0]>(
        'codexAccounts:pendingLoginUrlChanged',
        callback
      ),
    reauthenticate: (args: Parameters<CodexAccountsApi['reauthenticate']>[0]) =>
      hostCall<Awaited<ReturnType<CodexAccountsApi['reauthenticate']>>>(
        'codexAccounts.reauthenticate',
        args
      ),
    remove: (args: Parameters<CodexAccountsApi['remove']>[0]) =>
      hostCall<Awaited<ReturnType<CodexAccountsApi['remove']>>>('codexAccounts.remove', args),
    rename: (args: Parameters<CodexAccountsApi['rename']>[0]) =>
      hostCall<Awaited<ReturnType<CodexAccountsApi['rename']>>>('codexAccounts.rename', args),
    select: (args: Parameters<CodexAccountsApi['select']>[0]) =>
      hostCall<Awaited<ReturnType<CodexAccountsApi['select']>>>('codexAccounts.select', args),
    listStalePanes: (args: Parameters<CodexAccountsApi['listStalePanes']>[0]) =>
      hostCall<Awaited<ReturnType<CodexAccountsApi['listStalePanes']>>>(
        'codexAccounts.listStalePanes',
        args
      ),
    listRecordedPaneLanes: (args: Parameters<CodexAccountsApi['listRecordedPaneLanes']>[0]) =>
      hostCall<Awaited<ReturnType<CodexAccountsApi['listRecordedPaneLanes']>>>(
        'codexAccounts.listRecordedPaneLanes',
        args
      ),
    forgetStalePanes: (args: Parameters<CodexAccountsApi['forgetStalePanes']>[0]) =>
      hostCall<Awaited<ReturnType<CodexAccountsApi['forgetStalePanes']>>>(
        'codexAccounts.forgetStalePanes',
        args
      )
  }
}

export default registration
