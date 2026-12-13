import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type NotebookApi = PreloadApi['notebook']

const registration: NamespaceRegistration = {
  namespace: 'notebook',
  members: {
    listPythonEnvironments: (args: Parameters<NotebookApi['listPythonEnvironments']>[0]) =>
      hostCall<Awaited<ReturnType<NotebookApi['listPythonEnvironments']>>>(
        'notebook.listPythonEnvironments',
        args
      ),
    describePython: (args: Parameters<NotebookApi['describePython']>[0]) =>
      hostCall<Awaited<ReturnType<NotebookApi['describePython']>>>('notebook.describePython', args),
    startKernel: (args: Parameters<NotebookApi['startKernel']>[0]) =>
      hostCall<Awaited<ReturnType<NotebookApi['startKernel']>>>('notebook.startKernel', args),
    installIpykernel: (args: Parameters<NotebookApi['installIpykernel']>[0]) =>
      hostCall<Awaited<ReturnType<NotebookApi['installIpykernel']>>>(
        'notebook.installIpykernel',
        args
      ),
    createVenv: (args: Parameters<NotebookApi['createVenv']>[0]) =>
      hostCall<Awaited<ReturnType<NotebookApi['createVenv']>>>('notebook.createVenv', args),
    execute: (args: Parameters<NotebookApi['execute']>[0]) =>
      hostCall<Awaited<ReturnType<NotebookApi['execute']>>>('notebook.execute', args),
    interrupt: (args: Parameters<NotebookApi['interrupt']>[0]) =>
      hostCall<Awaited<ReturnType<NotebookApi['interrupt']>>>('notebook.interrupt', args),
    shutdownKernel: (args: Parameters<NotebookApi['shutdownKernel']>[0]) =>
      hostCall<Awaited<ReturnType<NotebookApi['shutdownKernel']>>>('notebook.shutdownKernel', args),
    onKernelFrame: (callback: Parameters<NotebookApi['onKernelFrame']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<NotebookApi['onKernelFrame']>[0]>[0]>(
        'notebook:kernelFrame',
        callback
      )
  }
}

export default registration
