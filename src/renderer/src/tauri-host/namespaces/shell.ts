import type { ExecutionHostId } from '../../../../shared/execution-host/execution-host'
import {
  validatePathExistenceBatch,
  type ShellPathExistence
} from '../../../../shared/file-access/path-existence-batch'
import type { ShellOpenLocalPathResult } from '../../../../shared/shell/opening/shell-open-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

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
    openPath: async (path: string, ownerHostId: ExecutionHostId): Promise<void> => {
      await openInFileManager(path, ownerHostId)
    }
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
