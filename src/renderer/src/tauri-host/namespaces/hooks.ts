import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type HooksApi = PreloadApi['hooks']

const registration: NamespaceRegistration = {
  namespace: 'hooks',
  members: {
    check: (args: Parameters<HooksApi['check']>[0]) =>
      hostCall<Awaited<ReturnType<HooksApi['check']>>>('hooks.check', args),
    inspectSetupScriptImports: (args: Parameters<HooksApi['inspectSetupScriptImports']>[0]) =>
      hostCall<Awaited<ReturnType<HooksApi['inspectSetupScriptImports']>>>(
        'hooks.inspectSetupScriptImports',
        args
      ),
    readIssueCommand: (args: Parameters<HooksApi['readIssueCommand']>[0]) =>
      hostCall<Awaited<ReturnType<HooksApi['readIssueCommand']>>>('hooks.readIssueCommand', args),
    writeIssueCommand: (args: Parameters<HooksApi['writeIssueCommand']>[0]) =>
      hostCall<Awaited<ReturnType<HooksApi['writeIssueCommand']>>>('hooks.writeIssueCommand', args)
  }
}

export default registration
