import type { PreloadApi } from '../../../../preload/api-types'
import type { ExecutionHostId } from '../../../../shared/execution-host/execution-host'
import {
  validatePathExistenceBatch,
  type ShellPathExistence
} from '../../../../shared/file-access/path-existence-batch'
import type { RepoIconPickResult } from '../../../../shared/repository/appearance/repo-icon-pick-failure-copy'
import type { RuntimeFileOpenPosition } from '../../../../shared/file-access/runtime-editor-file-open'
import type {
  ShellOpenFileResult,
  ShellOpenLocalPathResult
} from '../../../../shared/shell/opening/shell-open-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type ShellApi = PreloadApi['shell']

async function openInFileManager(
  path: string,
  ownerHostId: ExecutionHostId
): Promise<ShellOpenLocalPathResult> {
  return hostCall<ShellOpenLocalPathResult>('shell.openInFileManager', { path, ownerHostId })
}

const registration: NamespaceRegistration = {
  namespace: 'shell',
  members: {
    openUrl: async (url: string): Promise<void> => {
      await hostCall<null>('shell.openUrl', { url })
    },
    pathExists: (path: string): Promise<boolean> => hostCall<boolean>('shell.pathExists', { path }),
    pathsExist: (paths: string[]): Promise<ShellPathExistence[]> => {
      validatePathExistenceBatch(paths)
      return hostCall<ShellPathExistence[]>('shell.pathsExist', { paths })
    },
    openInFileManager: (path: string, ownerHostId: ExecutionHostId) =>
      openInFileManager(path, ownerHostId),
    openInExternalEditor: (request: Parameters<ShellApi['openInExternalEditor']>[0]) =>
      hostCall<Awaited<ReturnType<ShellApi['openInExternalEditor']>>>(
        'shell.openInExternalEditor',
        request
      ),
    openForwardedUrl: (request: Parameters<NonNullable<ShellApi['openForwardedUrl']>>[0]) =>
      hostCall<Awaited<ReturnType<NonNullable<ShellApi['openForwardedUrl']>>>>(
        'shell.openForwardedUrl',
        request
      ),
    openPath: async (path: string, ownerHostId: ExecutionHostId): Promise<void> => {
      await openInFileManager(path, ownerHostId)
    },
    openFilePath: (
      path: string,
      ownerHostId: ExecutionHostId,
      _location?: RuntimeFileOpenPosition
    ): Promise<boolean> => hostCall<boolean>('shell.openFilePath', { path, ownerHostId }),
    openFileUri: (uri: string, ownerHostId: ExecutionHostId): Promise<ShellOpenFileResult> =>
      hostCall<ShellOpenFileResult>('shell.openFileUri', { uri, ownerHostId }),
    pickAttachment: (): Promise<string | null> => hostCall<string | null>('shell.pickAttachment'),
    pickAttachments: (): Promise<string[]> => hostCall<string[]>('shell.pickAttachments'),
    pickImage: (): Promise<string | null> => hostCall<string | null>('shell.pickImage'),
    pickRepoIconImage: (): Promise<RepoIconPickResult> =>
      hostCall<RepoIconPickResult>('shell.pickRepoIconImage'),
    pickAudio: (): Promise<string | null> => hostCall<string | null>('shell.pickAudio'),
    pickDirectory: (args?: { defaultPath?: string }): Promise<string | null> =>
      hostCall<string | null>('shell.pickDirectory', args ?? {})
  },
  smoke: async () => {
    const exists = await hostCall<boolean>('shell.pathExists', { path: '/' })
    const batch = await hostCall<ShellPathExistence[]>('shell.pathsExist', {
      paths: ['/', '/nonexistent-orca-tauri-smoke-path']
    })
    return {
      shellRootExists: exists,
      shellBatchCount: batch.length
    }
  }
}

export default registration
