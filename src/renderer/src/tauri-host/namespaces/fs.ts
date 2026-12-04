import type { PreloadApi } from '../../../../preload/api-types'
import {
  validatePathExistenceBatch,
  type PathExistenceResult
} from '../../../../shared/file-access/path-existence-batch'
import { sortDirEntries } from '../../../../shared/file-listing/file-name-sort'
import type { WatchWorktreeResult } from '../../../../shared/file-watch/watch-worktree-result'
import {
  compareDiskWritePrecondition,
  diskConflictFromReadFailure,
  FILE_WRITE_UNCHANGED,
  type FileWriteResult
} from '../../../../shared/file-write/file-write-disk-precondition'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type FsApi = PreloadApi['fs']
type ReadFileResult = Awaited<ReturnType<FsApi['readFile']>>

function uint8ArrayToBase64(bytes: Uint8Array): string {
  let binary = ''
  const chunkSize = 0x8000
  for (let offset = 0; offset < bytes.length; offset += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(offset, offset + chunkSize))
  }
  return btoa(binary)
}

function base64ToUint8Array(base64: string): Uint8Array {
  const binary = atob(base64)
  const bytes = new Uint8Array(binary.length)
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i)
  }
  return bytes
}

async function writeFileWithPrecondition(
  args: Parameters<FsApi['writeFile']>[0]
): Promise<FileWriteResult> {
  if (args.diskPrecondition) {
    let current: string | null | undefined
    try {
      const existing = await hostCall<ReadFileResult>('fs.readFile', {
        filePath: args.filePath,
        connectionId: args.connectionId
      })
      current = existing.isBinary ? undefined : existing.content
    } catch (error) {
      const conflict = diskConflictFromReadFailure(args.diskPrecondition, error)
      if (conflict) {
        return { ok: false, diskConflict: conflict }
      }
      current = null
    }
    const comparison = compareDiskWritePrecondition(args.diskPrecondition, current, args.content)
    if (comparison === 'identical') {
      return FILE_WRITE_UNCHANGED
    }
    if (comparison !== null) {
      return { ok: false, diskConflict: comparison }
    }
  }
  return hostCall<FileWriteResult>('fs.writeFile', args)
}

const members = {
  getPathForFile: (file) => file.name,
  prepareDroppedPaths: (args) => hostCall('fs.prepareDroppedPaths', args),
  readFileChunk: (args) => hostCall('fs.readFileChunk', args),
  readDir: async (args) => sortDirEntries(await hostCall('fs.readDir', args)),
  readFile: (args) => hostCall('fs.readFile', args),
  readPreviewRange: async (args) => {
    const res = await hostCall<{ contentBase64: string }>('fs.readPreviewRange', args)
    return base64ToUint8Array(res.contentBase64)
  },
  grantRuntimeFilePreview: (args) => hostCall('fs.grantRuntimeFilePreview', args),
  readLocalLogTail: (args) => hostCall('fs.readLocalLogTail', args),
  startLocalLogTail: async (args) => {
    await hostCall<null>('fs.startLocalLogTail', args)
  },
  stopLocalLogTail: async (args) => {
    await hostCall<null>('fs.stopLocalLogTail', args)
  },
  onLocalLogTailChanged: (callback) => hostSubscribe('fs:localLogTailChanged', callback),
  downloadFile: (args) => hostCall('fs.downloadFile', args),
  downloadFolder: (args) => hostCall('fs.downloadFolder', args),
  saveDownloadedFile: (args) => hostCall('fs.saveDownloadedFile', args),
  startDownloadedFile: (args) => hostCall('fs.startDownloadedFile', args),
  appendDownloadedFileChunk: (args) => hostCall('fs.appendDownloadedFileChunk', args),
  finishDownloadedFile: (args) => hostCall('fs.finishDownloadedFile', args),
  cancelDownloadedFile: (args) => hostCall('fs.cancelDownloadedFile', args),
  listMarkdownDocuments: (args) => hostCall('fs.listMarkdownDocuments', args),
  writeFile: (args) => writeFileWithPrecondition(args),
  writeFileBytes: (args) => {
    if (!(args.bytes instanceof Uint8Array)) {
      return Promise.reject(new Error('Missing file content'))
    }
    return hostCall<FileWriteResult>('fs.writeFileBytes', {
      filePath: args.filePath,
      contentBase64: uint8ArrayToBase64(args.bytes),
      connectionId: args.connectionId,
      diskPrecondition: args.diskPrecondition
    })
  },
  createFile: async (args) => {
    await hostCall<null>('fs.createFile', args)
  },
  createDir: async (args) => {
    await hostCall<null>('fs.createDir', args)
  },
  rename: async (args) => {
    await hostCall<null>('fs.rename', args)
  },
  copy: async (args) => {
    await hostCall<null>('fs.copy', args)
  },
  deletePath: async (args) => {
    await hostCall<null>('fs.deletePath', args)
  },
  stat: (args) => hostCall('fs.stat', args),
  findSymlinkBelowRoot: (args) => hostCall('fs.findSymlinkBelowRoot', args),
  pathsExist: (args): Promise<PathExistenceResult[]> => {
    validatePathExistenceBatch(args.filePaths)
    return hostCall<PathExistenceResult[]>('fs.pathsExist', args)
  },
  pathExists: (args) => hostCall('fs.pathExists', args),
  listFiles: (args) => hostCall('fs.listFiles', args),
  cancelListFiles: async (args) => {
    await hostCall<null>('fs.cancelListFiles', args)
  },
  cancelSearch: async (args) => {
    await hostCall<null>('fs.cancelSearch', args)
  },
  search: (args) => hostCall('fs.search', args),
  importExternalPaths: (args) => hostCall('fs.importExternalPaths', args),
  stageExternalPathsForRuntimeUpload: (args) =>
    hostCall('fs.stageExternalPathsForRuntimeUpload', args),
  uploadExternalFileToRuntime: (args) => hostCall('fs.uploadExternalFileToRuntime', args),
  resolveDroppedPathsForAgent: (args) => hostCall('fs.resolveDroppedPathsForAgent', args),
  uploadPathsToAgentSessionAttachments: (args) =>
    hostCall('fs.uploadPathsToAgentSessionAttachments', args),
  watchWorktree: async (args): Promise<WatchWorktreeResult | undefined> => {
    const res = await hostCall<WatchWorktreeResult | null>('fs.watchWorktree', args)
    return res ?? undefined
  },
  unwatchWorktree: async (args) => {
    await hostCall<null>('fs.unwatchWorktree', args)
  },
  onFsChanged: (callback) => hostSubscribe('fs:changed', callback)
} satisfies Required<FsApi>

const registration: NamespaceRegistration = {
  namespace: 'fs',
  members,
  smoke: async () => {
    const denied = await members.pathExists({ filePath: '/etc/passwd' })
    return { fsUnauthorizedPathHidden: denied === false }
  }
}

export default registration
