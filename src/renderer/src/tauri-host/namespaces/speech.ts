import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type SpeechApi = PreloadApi['speech']

const registration: NamespaceRegistration = {
  namespace: 'speech',
  members: {
    getCatalog: () => hostCall<Awaited<ReturnType<SpeechApi['getCatalog']>>>('speech.getCatalog'),
    getModelStates: () =>
      hostCall<Awaited<ReturnType<SpeechApi['getModelStates']>>>('speech.getModelStates'),
    getOpenAiApiKeyStatus: () =>
      hostCall<Awaited<ReturnType<SpeechApi['getOpenAiApiKeyStatus']>>>(
        'speech.getOpenAiApiKeyStatus'
      ),
    saveOpenAiApiKey: (apiKey: Parameters<SpeechApi['saveOpenAiApiKey']>[0]) =>
      hostCall<Awaited<ReturnType<SpeechApi['saveOpenAiApiKey']>>>('speech.saveOpenAiApiKey', {
        apiKey
      }),
    clearOpenAiApiKey: () =>
      hostCall<Awaited<ReturnType<SpeechApi['clearOpenAiApiKey']>>>('speech.clearOpenAiApiKey'),
    getOpenAiCompatibleProvider: () =>
      hostCall<Awaited<ReturnType<SpeechApi['getOpenAiCompatibleProvider']>>>(
        'speech.getOpenAiCompatibleProvider'
      ),
    saveOpenAiCompatibleProvider: (
      provider: Parameters<SpeechApi['saveOpenAiCompatibleProvider']>[0]
    ) =>
      hostCall<Awaited<ReturnType<SpeechApi['saveOpenAiCompatibleProvider']>>>(
        'speech.saveOpenAiCompatibleProvider',
        provider
      ),
    clearOpenAiCompatibleProvider: () =>
      hostCall<Awaited<ReturnType<SpeechApi['clearOpenAiCompatibleProvider']>>>(
        'speech.clearOpenAiCompatibleProvider'
      ),
    downloadModel: (modelId: Parameters<SpeechApi['downloadModel']>[0]) =>
      hostCall<Awaited<ReturnType<SpeechApi['downloadModel']>>>('speech.downloadModel', {
        modelId
      }),
    cancelDownload: (modelId: Parameters<SpeechApi['cancelDownload']>[0]) =>
      hostCall<Awaited<ReturnType<SpeechApi['cancelDownload']>>>('speech.cancelDownload', {
        modelId
      }),
    deleteModel: (modelId: Parameters<SpeechApi['deleteModel']>[0]) =>
      hostCall<Awaited<ReturnType<SpeechApi['deleteModel']>>>('speech.deleteModel', { modelId }),
    startDictation: (
      modelId: Parameters<SpeechApi['startDictation']>[0],
      context: Parameters<SpeechApi['startDictation']>[1],
      sessionId: Parameters<SpeechApi['startDictation']>[2]
    ) =>
      hostCall<Awaited<ReturnType<SpeechApi['startDictation']>>>('speech.startDictation', {
        modelId,
        context,
        sessionId
      }),
    feedAudio: (
      samples: Parameters<SpeechApi['feedAudio']>[0],
      sampleRate: Parameters<SpeechApi['feedAudio']>[1],
      sessionId?: Parameters<SpeechApi['feedAudio']>[2]
    ) =>
      hostCall<Awaited<ReturnType<SpeechApi['feedAudio']>>>('speech.feedAudio', {
        samples: Array.from(samples),
        sampleRate,
        sessionId
      }),
    stopDictation: (sessionId?: Parameters<SpeechApi['stopDictation']>[0]) =>
      hostCall<Awaited<ReturnType<SpeechApi['stopDictation']>>>('speech.stopDictation', {
        sessionId
      }),
    cancelDictation: (sessionId: Parameters<SpeechApi['cancelDictation']>[0]) =>
      hostCall<Awaited<ReturnType<SpeechApi['cancelDictation']>>>('speech.cancelDictation', {
        sessionId
      }),
    cleanUpDictation: (
      text: Parameters<NonNullable<SpeechApi['cleanUpDictation']>>[0],
      context: Parameters<NonNullable<SpeechApi['cleanUpDictation']>>[1],
      requestId: Parameters<NonNullable<SpeechApi['cleanUpDictation']>>[2]
    ) =>
      hostCall<Awaited<ReturnType<NonNullable<SpeechApi['cleanUpDictation']>>>>(
        'speech.cleanUpDictation',
        { text, context, requestId }
      ),
    cancelDictationCleanup: (
      requestId: Parameters<NonNullable<SpeechApi['cancelDictationCleanup']>>[0]
    ) =>
      hostCall<Awaited<ReturnType<NonNullable<SpeechApi['cancelDictationCleanup']>>>>(
        'speech.cancelDictationCleanup',
        { requestId }
      ),
    onPartialTranscript: (
      callback: Parameters<SpeechApi['onPartialTranscript']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<SpeechApi['onPartialTranscript']>[0]>[0]>(
        'speech:partialTranscript',
        callback
      ),
    onFinalTranscript: (callback: Parameters<SpeechApi['onFinalTranscript']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<SpeechApi['onFinalTranscript']>[0]>[0]>(
        'speech:finalTranscript',
        callback
      ),
    onSpeechPending: (callback: Parameters<SpeechApi['onSpeechPending']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<SpeechApi['onSpeechPending']>[0]>[0]>(
        'speech:speechPending',
        callback
      ),
    onDownloadProgress: (callback: Parameters<SpeechApi['onDownloadProgress']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<SpeechApi['onDownloadProgress']>[0]>[0]>(
        'speech:downloadProgress',
        callback
      ),
    onReady: (callback: Parameters<SpeechApi['onReady']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<SpeechApi['onReady']>[0]>[0]>('speech:ready', callback),
    onStopped: (callback: Parameters<SpeechApi['onStopped']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<SpeechApi['onStopped']>[0]>[0]>(
        'speech:stopped',
        callback
      ),
    onError: (callback: Parameters<SpeechApi['onError']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<SpeechApi['onError']>[0]>[0]>('speech:error', callback)
  }
}

export default registration
