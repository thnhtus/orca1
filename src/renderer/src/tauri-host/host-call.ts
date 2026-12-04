type TauriInvoke = (command: string, args?: Record<string, unknown>) => Promise<unknown>

export type HostCallOptions = {
  /** Aborts this call in the Rust host when the signal fires (`host_cancel`). */
  signal?: AbortSignal
}

let requestCounter = 0

function nextRequestId(): string {
  requestCounter += 1
  return `${Date.now().toString(36)}-${requestCounter.toString(36)}`
}

// Why: only the Tauri host exposes the internals slot; its absence means an Electron or web
// renderer booted and must keep using the preload/web bridge instead.
export function resolveTauriInvoke(target: Window = window): TauriInvoke | null {
  // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: Tauri injects __TAURI_INTERNALS__ before renderer modules run; no static type describes it.
  const internals = (target as unknown as { __TAURI_INTERNALS__?: { invoke?: TauriInvoke } })
    .__TAURI_INTERNALS__
  return typeof internals?.invoke === 'function' ? internals.invoke.bind(internals) : null
}

export function requireTauriInvoke(target: Window = window): TauriInvoke {
  const invoke = resolveTauriInvoke(target)
  if (!invoke) {
    throw new Error('Tauri host API unavailable: window.__TAURI_INTERNALS__ is missing')
  }
  return invoke
}

/** Structured rejection from the Rust host (`native/orca-tauri/src/host_error.rs`). */
export class HostCallError extends Error {
  readonly code: string
  readonly retryable: boolean

  constructor(code: string, message: string, retryable: boolean) {
    super(message)
    this.name = 'HostCallError'
    this.code = code
    this.retryable = retryable
  }
}

// Why: Rust rejects with either a plain string (handlers return `Result<_, String>`) or an already
// structured object, so both shapes collapse into one class the renderer can branch on.
function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

function normalizeHostError(rejection: unknown): HostCallError {
  if (rejection instanceof HostCallError) {
    return rejection
  }
  if (rejection instanceof Error) {
    return new HostCallError('unknown', rejection.message, false)
  }
  if (typeof rejection === 'string') {
    return new HostCallError('unknown', rejection, false)
  }
  if (isRecord(rejection) && typeof rejection['message'] === 'string') {
    const code = rejection['code']
    return new HostCallError(
      typeof code === 'string' ? code : 'unknown',
      rejection['message'],
      rejection['retryable'] === true
    )
  }
  return new HostCallError('unknown', String(rejection), false)
}

/** Calls one Rust `host_call` method; every renderer host path goes through this single seam. */
export function hostCall<T>(
  method: string,
  params?: unknown,
  options?: HostCallOptions
): Promise<T> {
  const invoke = requireTauriInvoke()
  const { signal } = options ?? {}
  if (signal?.aborted) {
    return Promise.reject(new HostCallError('cancelled', `${method} cancelled`, false))
  }
  const requestId = signal ? nextRequestId() : undefined
  const abort = (): void => {
    if (requestId) {
      void invoke('host_cancel', { requestId }).catch(() => {})
    }
  }
  signal?.addEventListener('abort', abort, { once: true })
  // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: the Rust dispatcher returns the JSON of T by contract; each migrated namespace validates its own payload.
  return invoke('host_call', { method, params, requestId })
    .catch((rejection: unknown) => {
      if (signal?.aborted) {
        throw new HostCallError('cancelled', `${method} cancelled`, false)
      }
      throw normalizeHostError(rejection)
    })
    .finally(() => {
      signal?.removeEventListener('abort', abort)
    }) as Promise<T>
}

export class HostMethodNotMigratedError extends Error {
  readonly code = 'not_implemented'
  readonly retryable = false

  constructor(namespace: string, member: string) {
    super(
      `window.api.${namespace}.${member} is not implemented on the Tauri host yet; ` +
        'implement the Rust command instead of returning a default'
    )
    this.name = 'HostMethodNotMigratedError'
  }
}

/**
 * Namespace whose implemented members resolve and whose remaining members reject loudly, so a
 * half-migrated namespace cannot silently hand back `undefined`.
 */
export function createMergedNamespaceProxy<T extends object>(
  namespace: string,
  migratedMembers: Record<string, unknown>
): T {
  // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: the proxy answers every property lookup, so it stands in for any namespace shape.
  return new Proxy(migratedMembers as T, {
    get: (members, member) => {
      if (typeof member === 'symbol' || member === 'then') {
        return undefined
      }
      if (Object.hasOwn(members, member)) {
        return members[member]
      }
      return () => Promise.reject(new HostMethodNotMigratedError(namespace, String(member)))
    }
  })
}

/** Proxy that rejects every unmigrated member so a missing feature can never look like success. */
export function createUnmigratedNamespaceProxy<T extends object>(namespace: string): T {
  // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: the proxy answers every property lookup, so it stands in for any namespace shape.
  return new Proxy({} as T, {
    get: (_target, member) => {
      if (member === 'then' || typeof member === 'symbol') {
        return undefined
      }
      return () => Promise.reject(new HostMethodNotMigratedError(namespace, String(member)))
    }
  })
}
