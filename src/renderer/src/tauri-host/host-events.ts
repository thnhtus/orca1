import { resolveTauriInvoke } from './host-call'

type TauriEventInternals = {
  transformCallback?: (
    callback: (event: { event: string; id: number; payload: unknown }) => void
  ) => number
  unregisterCallback?: (id: number) => void
}

type TauriEventPluginInternals = {
  unregisterListener?: (event: string, eventId: number) => void
}

const EVENT_PREFIX = 'host:'

// Why: Electron's `ipcRenderer.on` registers synchronously but Tauri's `plugin:event|listen` is a
// promise, so a caller that emits in the same tick would lose the event. Callers that need the
// listener to be live before they act await this.
const registrationByNamespace = new Map<string, Promise<unknown>>()

export function awaitHostEventRegistration(namespace?: string): Promise<unknown> {
  if (namespace !== undefined) {
    return registrationByNamespace.get(namespace) ?? Promise.resolve()
  }
  return Promise.all(registrationByNamespace.values())
}

function readEventInternals(): {
  transformCallback: NonNullable<TauriEventInternals['transformCallback']>
  unregisterCallback?: TauriEventInternals['unregisterCallback']
  unregisterListener?: TauriEventPluginInternals['unregisterListener']
} | null {
  // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: Tauri injects `__TAURI_INTERNALS__` and `__TAURI_EVENT_PLUGIN_INTERNALS__` before renderer modules run; no static `Window` type describes these optional slots.
  const native = window as unknown as {
    __TAURI_INTERNALS__?: TauriEventInternals
    __TAURI_EVENT_PLUGIN_INTERNALS__?: TauriEventPluginInternals
  }
  const internals = native.__TAURI_INTERNALS__
  const plugin = native.__TAURI_EVENT_PLUGIN_INTERNALS__
  if (typeof internals?.transformCallback !== 'function') {
    return null
  }
  return {
    transformCallback: internals.transformCallback,
    unregisterCallback: internals.unregisterCallback,
    unregisterListener: plugin?.unregisterListener
  }
}

/**
 * Subscribes to one host event namespace, mirroring Electron's `ipcRenderer.on` shape: the caller
 * gets an unsubscribe function and never has to await, so renderer code keeps its existing
 * synchronous subscribe/cleanup pattern.
 *
 * Why not `@tauri-apps/api/event`: that module is async (`listen` returns a Promise), which would
 * leak into every call site; this reuses the same internals it wraps, synchronously.
 */
export function hostSubscribe<T>(namespace: string, listener: (payload: T) => void): () => void {
  const internals = readEventInternals()
  if (!internals) {
    // Why: an unmigrated event must fail loudly instead of silently never firing, or a feature
    // looks healthy while it never updates.
    throw new Error(
      `window.api.${namespace}.on* is not implemented on the Tauri host yet: no Tauri event internals`
    )
  }
  const event = `${EVENT_PREFIX}${namespace}`
  let active = true

  const handlerId = internals.transformCallback((incoming) => {
    if (incoming.event === event) {
      // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: Rust host_emit serializes the typed event payload for this namespace.
      listener(incoming.payload as T)
    }
  })
  const target = { kind: 'Any' }
  const invoke = resolveTauriInvoke()
  const registration =
    invoke?.('plugin:event|listen', { event, target, handler: handlerId }) ?? Promise.resolve()
  registrationByNamespace.set(namespace, registration)
  void registration.catch(() => {
    // Registration failure surfaces on first emit; the unsubscribe below still stops delivery.
  })

  return () => {
    if (!active) {
      return
    }
    active = false
    registrationByNamespace.delete(namespace)
    internals.unregisterListener?.(event, handlerId)
    internals.unregisterCallback?.(handlerId)
  }
}
