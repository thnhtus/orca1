import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type ClaudeAccountsApi = PreloadApi['claudeAccounts']

const registration: NamespaceRegistration = {
  namespace: 'claudeAccounts',
  members: {
    list: () => hostCall<Awaited<ReturnType<ClaudeAccountsApi['list']>>>('claudeAccounts.list'),
    add: (args?: Parameters<ClaudeAccountsApi['add']>[0]) =>
      hostCall<Awaited<ReturnType<ClaudeAccountsApi['add']>>>('claudeAccounts.add', args ?? {}),
    cancelPendingLogin: () =>
      hostCall<Awaited<ReturnType<ClaudeAccountsApi['cancelPendingLogin']>>>(
        'claudeAccounts.cancelPendingLogin'
      ),
    reauthenticate: (args: Parameters<ClaudeAccountsApi['reauthenticate']>[0]) =>
      hostCall<Awaited<ReturnType<ClaudeAccountsApi['reauthenticate']>>>(
        'claudeAccounts.reauthenticate',
        args
      ),
    waitForSignInLink: () =>
      hostCall<Awaited<ReturnType<ClaudeAccountsApi['waitForSignInLink']>>>(
        'claudeAccounts.waitForSignInLink'
      ),
    remove: (args: Parameters<ClaudeAccountsApi['remove']>[0]) =>
      hostCall<Awaited<ReturnType<ClaudeAccountsApi['remove']>>>('claudeAccounts.remove', args),
    rename: (args: Parameters<ClaudeAccountsApi['rename']>[0]) =>
      hostCall<Awaited<ReturnType<ClaudeAccountsApi['rename']>>>('claudeAccounts.rename', args),
    select: (args: Parameters<ClaudeAccountsApi['select']>[0]) =>
      hostCall<Awaited<ReturnType<ClaudeAccountsApi['select']>>>('claudeAccounts.select', args),
    moveUnheldRunningSessions: (
      args: Parameters<NonNullable<ClaudeAccountsApi['moveUnheldRunningSessions']>>[0]
    ) =>
      hostCall<Awaited<ReturnType<NonNullable<ClaudeAccountsApi['moveUnheldRunningSessions']>>>>(
        'claudeAccounts.moveUnheldRunningSessions',
        args
      ),
    onSelectedElsewhere: (
      callback: Parameters<NonNullable<ClaudeAccountsApi['onSelectedElsewhere']>>[0]
    ): (() => void) =>
      hostSubscribe<
        Parameters<Parameters<NonNullable<ClaudeAccountsApi['onSelectedElsewhere']>>[0]>[0]
      >('claudeAccounts:selectedElsewhere', callback)
  }
}

export default registration
