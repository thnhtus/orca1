import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type LinkPreviewApi = PreloadApi['linkPreview']

const registration: NamespaceRegistration = {
  namespace: 'linkPreview',
  members: {
    get: (request: Parameters<LinkPreviewApi['get']>[0]): ReturnType<LinkPreviewApi['get']> =>
      hostCall<Awaited<ReturnType<LinkPreviewApi['get']>>>('linkPreview.get', request)
  }
}

export default registration
