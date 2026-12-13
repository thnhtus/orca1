import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type GithubCache = Awaited<ReturnType<PreloadApi['cache']['getGitHub']>>

// Electron keeps this cache in a memory-only sidecar (`orca-github-cache.db`) that is deliberately
// excluded from the profile state save. The host stores it as one profile-state domain instead:
// the renderer treats the cache as disposable and re-polls after every failure.
const registration: NamespaceRegistration = {
  namespace: 'cache',
  members: {
    getGitHub: (): Promise<GithubCache> => hostCall<GithubCache>('cache.getGitHub'),
    setGitHub: (args: { cache: GithubCache }): Promise<void> =>
      hostCall<void>('cache.setGitHub', { cache: args.cache })
  },
  smoke: async () => {
    const cache = await hostCall<GithubCache>('cache.getGitHub')
    return {
      cacheGithubHalves: `${Object.keys(cache.pr).length}/${Object.keys(cache.issue).length}`
    }
  }
}

export default registration
