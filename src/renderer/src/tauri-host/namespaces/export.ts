import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type ExportApi = PreloadApi['export']

const registration: NamespaceRegistration = {
  namespace: 'export',
  members: {
    htmlToPdf: (args: Parameters<ExportApi['htmlToPdf']>[0]) =>
      hostCall<Awaited<ReturnType<ExportApi['htmlToPdf']>>>('export.htmlToPdf', args)
  }
}

export default registration
