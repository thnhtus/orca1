import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'backgroundWorker',
  members: {
    onPaused: (callback: () => void) => hostSubscribe('backgroundWorker:paused', callback),
    onResumed: (callback: () => void) => hostSubscribe('backgroundWorker:resumed', callback),
    isPaused: (): Promise<boolean> => hostCall<boolean>('backgroundWorker.isPaused'),
    retry: (): Promise<void> => hostCall<void>('backgroundWorker.retry')
  },
  smoke: async () => ({
    backgroundWorkerPaused: await hostCall<boolean>('backgroundWorker.isPaused')
  })
}

export default registration
