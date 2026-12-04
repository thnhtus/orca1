import type { PreloadApi } from '../../../../preload/api-types'
import {
  LOCAL_EXECUTION_HOST_ID,
  normalizeExecutionHostId,
  type ExecutionHostId
} from '../../../../shared/execution-host/execution-host'
import { getDefaultWorkspaceSession } from '../../../../shared/orca-profiles/constants'
import type {
  WorkspaceSessionSetOptions,
  WorkspaceSessionSetResult
} from '../../../../shared/workspace-session/desktop-relay-write'
import type {
  WorkspaceSessionPatch,
  WorkspaceSessionState
} from '../../../../shared/workspace-session/workspace-session-state-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type SessionApi = PreloadApi['session']

async function readSession(hostId?: ExecutionHostId): Promise<WorkspaceSessionState> {
  const normalized = normalizeExecutionHostId(hostId) ?? LOCAL_EXECUTION_HOST_ID
  const stored = await hostCall<Partial<WorkspaceSessionState>>('session.get', {
    hostId: normalized
  })
  return { ...getDefaultWorkspaceSession(), ...stored }
}

async function listSessionHostIds(): Promise<ExecutionHostId[]> {
  const raw = await hostCall<string[]>('session.listHostIds')
  const ids = new Set<ExecutionHostId>([LOCAL_EXECUTION_HOST_ID])
  for (const key of raw) {
    const normalized = normalizeExecutionHostId(key)
    if (normalized) {
      ids.add(normalized)
    }
  }
  return [...ids]
}

const registration: NamespaceRegistration = {
  namespace: 'session',
  members: {
    get: (hostId?: ExecutionHostId) => readSession(hostId),
    listHostIds: () => listSessionHostIds(),
    set: (
      state: WorkspaceSessionState,
      hostId?: ExecutionHostId,
      _options?: WorkspaceSessionSetOptions
    ): Promise<WorkspaceSessionSetResult> =>
      hostCall<WorkspaceSessionSetResult>('session.set', {
        state,
        hostId: normalizeExecutionHostId(hostId) ?? LOCAL_EXECUTION_HOST_ID
      }),
    patch: async (patch: WorkspaceSessionPatch, hostId?: ExecutionHostId): Promise<void> => {
      await hostCall<null>('session.patch', {
        patch,
        hostId: normalizeExecutionHostId(hostId) ?? LOCAL_EXECUTION_HOST_ID
      })
    },
    patchEntries: (
      args: Parameters<NonNullable<SessionApi['patchEntries']>>[0],
      hostId?: ExecutionHostId,
      relays?: Parameters<NonNullable<SessionApi['patchEntries']>>[2]
    ) =>
      hostCall<Awaited<ReturnType<NonNullable<SessionApi['patchEntries']>>>>(
        'session.patchEntries',
        {
          args,
          hostId: normalizeExecutionHostId(hostId) ?? LOCAL_EXECUTION_HOST_ID,
          relays
        }
      ),
    desktopRelaysVersion: (): Promise<number> => hostCall<number>('session.desktopRelaysVersion'),
    applyDesktopRelays: (args: Parameters<NonNullable<SessionApi['applyDesktopRelays']>>[0]) =>
      hostCall<Awaited<ReturnType<NonNullable<SessionApi['applyDesktopRelays']>>>>(
        'session.applyDesktopRelays',
        args
      ),
    closeTerminalSurface: async (
      args: Parameters<SessionApi['closeTerminalSurface']>[0]
    ): Promise<void> => {
      await hostCall<null>('session.closeTerminalSurface', args)
    },
    readTerminalScrollback: (
      args: Parameters<SessionApi['readTerminalScrollback']>[0]
    ): Promise<string | null> => hostCall<string | null>('session.readTerminalScrollback', args),
    // The Rust host commits profile-state SQLite transactions synchronously, so flush is durable.
    flush: async (): Promise<void> => {}
  },
  smoke: async () => {
    const hostIds = await listSessionHostIds()
    const localSession = await readSession()
    return {
      sessionHostCount: hostIds.length,
      sessionHasTabsMap: typeof localSession.tabsByWorktree === 'object'
    }
  }
}

export default registration
