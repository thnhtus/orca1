import type { PreloadApi } from '../../../../preload/api-types'
import type { LocalLogTailReadResult } from '../../../../shared/file-content/local-log-tail-types'
import type { RuntimeFileReadChunkResult } from '../../../../shared/file-content/runtime-file-read'
import type { SearchResult } from '../../../../shared/file-search/code-search-types'
import {
  validatePathExistenceBatch,
  type PathExistenceResult
} from '../../../../shared/file-access/path-existence-batch'
import type { DirEntry } from '../../../../shared/file-listing/directory-entry'
import type { MarkdownDocument } from '../../../../shared/file-listing/file-document'
import { sortDirEntries } from '../../../../shared/file-listing/file-name-sort'
import {
  compareDiskWritePrecondition,
  diskConflictFromReadFailure,
  FILE_WRITE_UNCHANGED,
  type FileWriteResult
} from '../../../../shared/file-write/file-write-disk-precondition'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type FsApi = PreloadApi['fs']
type ReadFileResult = Awaited<ReturnType<FsApi['readFile']>>
type StatResult = Awaited<ReturnType<FsApi['stat']>>

function uint8ArrayToBase64(bytes: Uint8Array): string {
  let binary = ''
  const chunkSize = 0x8000
  for (let offset = 0; offset < bytes.length; offset += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(offset, offset + chunkSize))
  }
  return btoa(binary)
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

const registration: NamespaceRegistration = {
  namespace: 'fs',
  members: {
    readDir: async (args: Parameters<FsApi['readDir']>[0]): Promise<DirEntry[]> => {
      const entries = await hostCall<DirEntry[]>('fs.readDir', args)
      return sortDirEntries(entries)
    },
    readFile: (args: Parameters<FsApi['readFile']>[0]): Promise<ReadFileResult> =>
      hostCall<ReadFileResult>('fs.readFile', args),
    readFileChunk: (
      args: Parameters<FsApi['readFileChunk']>[0]
    ): Promise<RuntimeFileReadChunkResult> =>
      hostCall<RuntimeFileReadChunkResult>('fs.readFileChunk', args),
    writeFile: (args: Parameters<FsApi['writeFile']>[0]): Promise<FileWriteResult> =>
      writeFileWithPrecondition(args),
    writeFileBytes: (
      args: Parameters<NonNullable<FsApi['writeFileBytes']>>[0]
    ): Promise<FileWriteResult> => {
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
    readLocalLogTail: (
      args: Parameters<FsApi['readLocalLogTail']>[0]
    ): Promise<LocalLogTailReadResult> =>
      hostCall<LocalLogTailReadResult>('fs.readLocalLogTail', args),
    listMarkdownDocuments: (
      args: Parameters<FsApi['listMarkdownDocuments']>[0]
    ): Promise<MarkdownDocument[]> =>
      hostCall<MarkdownDocument[]>('fs.listMarkdownDocuments', args),
    findSymlinkBelowRoot: (
      args: Parameters<FsApi['findSymlinkBelowRoot']>[0]
    ): Promise<string | null> => hostCall<string | null>('fs.findSymlinkBelowRoot', args),
    cancelListFiles: async (args: Parameters<FsApi['cancelListFiles']>[0]): Promise<void> => {
      await hostCall<null>('fs.cancelListFiles', args)
    },
    cancelSearch: async (args: Parameters<FsApi['cancelSearch']>[0]): Promise<void> => {
      await hostCall<null>('fs.cancelSearch', args)
    },
    createFile: async (args: Parameters<FsApi['createFile']>[0]): Promise<void> => {
      await hostCall<null>('fs.createFile', args)
    },
    createDir: async (args: Parameters<FsApi['createDir']>[0]): Promise<void> => {
      await hostCall<null>('fs.createDir', args)
    },
    rename: async (args: Parameters<FsApi['rename']>[0]): Promise<void> => {
      await hostCall<null>('fs.rename', args)
    },
    copy: async (args: Parameters<FsApi['copy']>[0]): Promise<void> => {
      await hostCall<null>('fs.copy', args)
    },
    deletePath: async (args: Parameters<FsApi['deletePath']>[0]): Promise<void> => {
      await hostCall<null>('fs.deletePath', args)
    },
    stat: (args: Parameters<FsApi['stat']>[0]): Promise<StatResult> =>
      hostCall<StatResult>('fs.stat', args),
    pathExists: (args: Parameters<FsApi['pathExists']>[0]): Promise<boolean> =>
      hostCall<boolean>('fs.pathExists', args),
    pathsExist: (args: {
      filePaths: string[]
      connectionId?: string
    }): Promise<PathExistenceResult[]> => {
      validatePathExistenceBatch(args.filePaths)
      return hostCall<PathExistenceResult[]>('fs.pathsExist', args)
    },
    listFiles: (args: Parameters<FsApi['listFiles']>[0]): Promise<string[]> =>
      hostCall<string[]>('fs.listFiles', args),
    search: (args: Parameters<FsApi['search']>[0]): Promise<SearchResult> =>
      hostCall<SearchResult>('fs.search', args)
  },
  smoke: async () => {
    const denied = await hostCall<boolean>('fs.pathExists', {
      filePath: '/etc/passwd'
    })
    return { fsUnauthorizedPathHidden: denied === false }
  }
}

export default registration
