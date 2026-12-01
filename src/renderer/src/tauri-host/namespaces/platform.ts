import type { PreloadApi } from '../../../../preload/api-types'
import { readInjectedPlatform } from '../injected'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'platform',
  members: { get: () => readInjectedPlatform() }
}

export default registration

export type { PreloadApi }
