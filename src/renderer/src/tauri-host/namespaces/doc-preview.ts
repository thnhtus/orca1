import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type DocPreviewApi = PreloadApi['docPreview']

const registration: NamespaceRegistration = {
  namespace: 'docPreview',
  members: {
    mintGrant: (request: Parameters<DocPreviewApi['mintGrant']>[0]) =>
      hostCall<Awaited<ReturnType<DocPreviewApi['mintGrant']>>>('docPreview.mintGrant', request),
    revokeGrant: (grantId: Parameters<DocPreviewApi['revokeGrant']>[0]) =>
      hostCall<boolean>('docPreview.revokeGrant', { grantId }),
    authorizeDirectory: (
      grantId: Parameters<DocPreviewApi['authorizeDirectory']>[0],
      relativePath: Parameters<DocPreviewApi['authorizeDirectory']>[1]
    ) => hostCall<boolean>('docPreview.authorizeDirectory', { grantId, relativePath }),
    onExternalLink: (callback: Parameters<DocPreviewApi['onExternalLink']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<DocPreviewApi['onExternalLink']>[0]>[0]>(
        'docPreview:externalLink',
        callback
      ),
    onLoadFailure: (callback: Parameters<DocPreviewApi['onLoadFailure']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<DocPreviewApi['onLoadFailure']>[0]>[0]>(
        'docPreview:loadFailure',
        callback
      )
  }
}

export default registration
