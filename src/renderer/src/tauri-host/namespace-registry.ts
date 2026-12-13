import type { PreloadApi } from '../../../preload/api-types'

/**
 * One migrated preload namespace. A namespace is migrated by adding a file to
 * `src/renderer/src/tauri-host/namespaces/`; the registry discovers it, so no shared file changes
 * and parallel migrations never conflict.
 */
export type NamespaceRegistration = (
  | { namespace: keyof PreloadApi; members: Record<string, unknown>; value?: undefined }
  | { namespace: keyof PreloadApi; value: unknown; members?: undefined }
) & {
  /** Optional real-host assertion run by the bridge smoke page; must stay side-effect free. */
  smoke?: () => Promise<Record<string, unknown>>
}

type NamespaceModule = { default: NamespaceRegistration }

const discovered = import.meta.glob<NamespaceModule>('./namespaces/*.ts', { eager: true })

export const namespaceRegistrations: NamespaceRegistration[] = Object.values(discovered).map(
  (module) => module.default
)

export function findNamespaceRegistration(namespace: string): NamespaceRegistration | undefined {
  return namespaceRegistrations.find((registration) => registration.namespace === namespace)
}
