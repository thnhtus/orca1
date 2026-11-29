type TauriInvoke = (command: string, args?: Record<string, unknown>) => Promise<unknown>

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

/** Calls one Rust `host_call` method; every renderer host path goes through this single seam. */
export function hostCall<T>(method: string, params?: unknown): Promise<T> {
  // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: the Rust dispatcher returns the JSON of T by contract; each migrated namespace validates its own payload.
  return requireTauriInvoke()('host_call', { method, params }) as Promise<T>
}

export class HostMethodNotMigratedError extends Error {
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
