import { describe, expect, it, vi } from 'vitest'
import { HostCallError, HostMethodNotMigratedError, hostCall } from './host-call'

type Invoke = (command: string, args?: Record<string, unknown>) => Promise<unknown>

function installInvoke(invoke: Invoke): void {
  Object.defineProperty(globalThis, 'window', {
    value: { __TAURI_INTERNALS__: { invoke } },
    configurable: true
  })
}

async function caught(promise: Promise<unknown>): Promise<unknown> {
  return promise.then(
    () => undefined,
    (error: unknown) => error
  )
}

describe('hostCall error and cancellation seam', () => {
  it('maps a structured Rust rejection onto HostCallError fields', async () => {
    installInvoke(() =>
      Promise.reject({
        code: 'timeout',
        message: 'read daemon response: timed out',
        retryable: true
      })
    )
    const error = await caught(hostCall('pty.listSessions'))
    expect(error).toBeInstanceOf(HostCallError)
    expect(error).toMatchObject({
      code: 'timeout',
      retryable: true,
      message: 'read daemon response: timed out'
    })
  })

  it('keeps a plain string rejection readable and non-retryable', async () => {
    installInvoke(() => Promise.reject('unknown host method: nope.nope'))
    const error = await caught(hostCall('nope.nope'))
    expect(error).toBeInstanceOf(HostCallError)
    expect(error).toMatchObject({
      code: 'unknown',
      message: 'unknown host method: nope.nope',
      retryable: false
    })
  })

  it('sends host_cancel with the requestId when the signal aborts', async () => {
    const calls: string[] = []
    let requestId: unknown
    installInvoke((command, args) => {
      calls.push(command)
      if (command === 'host_call') {
        requestId = args?.['requestId']
        // Emulates a long handler that only settles once it observes the cancel.
        return new Promise((_resolve, reject) => {
          setTimeout(() => reject('fs.search cancelled'), 5)
        })
      }
      return Promise.resolve(true)
    })

    const controller = new AbortController()
    const pending = hostCall('fs.search', { root: '/tmp' }, { signal: controller.signal })
    controller.abort()
    const error = await caught(pending)

    expect(typeof requestId).toBe('string')
    expect(calls).toEqual(['host_call', 'host_cancel'])
    expect(error).toMatchObject({ code: 'cancelled' })
  })

  it('rejects before invoking when the signal is already aborted', async () => {
    const invoke = vi.fn()
    installInvoke(invoke)
    const controller = new AbortController()
    controller.abort()
    const error = await caught(hostCall('git.status', {}, { signal: controller.signal }))
    expect(error).toMatchObject({ code: 'cancelled' })
    expect(invoke).not.toHaveBeenCalled()
  })

  it('exposes a not_implemented code on the unmigrated proxy error', () => {
    const error = new HostMethodNotMigratedError('speech', 'speak')
    expect(error).toMatchObject({ code: 'not_implemented', retryable: false })
  })
})
