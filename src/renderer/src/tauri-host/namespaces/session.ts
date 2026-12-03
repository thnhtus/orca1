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
