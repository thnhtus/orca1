import type { PreloadApi } from '../../../preload/api-types'
import {
  createMergedNamespaceProxy,
  createUnmigratedNamespaceProxy,
  resolveTauriInvoke
} from './host-call'
import { readInjectedPlatform } from './injected'
import { namespaceRegistrations } from './namespace-registry'

export function isTauriHost(target: Window = window): boolean {
  return resolveTauriInvoke(target) !== null
}

/** Only migrated namespaces are filled in; everything else rejects instead of returning a default. */
export function createTauriPreloadApi(target: Window = window): PreloadApi {
  // Fail fast when the host init script did not run, instead of failing on the first member call.
  readInjectedPlatform(target)

  const migrated: Partial<PreloadApi> = {}
  for (const registration of namespaceRegistrations) {
    if (registration.members !== undefined) {
      Object.assign(migrated, {
        [registration.namespace]: createMergedNamespaceProxy(
          String(registration.namespace),
          registration.members
        )
      })
    } else {
      Object.assign(migrated, {
        [registration.namespace]: registration.value
      })
    }
  }

  const proxy = new Proxy(migrated, {
    get: (namespaceMap, namespace) => {
      if (typeof namespace === 'symbol') {
        return undefined
      }
      // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: symbol keys returned above; remaining keys are PreloadApi namespace names.
      const migratedNamespace = namespaceMap[namespace as keyof PreloadApi]
      return migratedNamespace ?? createUnmigratedNamespaceProxy(String(namespace))
    }
  })
  // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: the proxy answers every namespace, migrating registered members and rejecting the rest.
  return proxy as PreloadApi
}

export function installTauriPreloadApiIfPresent(target: Window = window): boolean {
  if (!isTauriHost(target)) {
    return false
  }
  target.api = createTauriPreloadApi(target)
  return true
}
