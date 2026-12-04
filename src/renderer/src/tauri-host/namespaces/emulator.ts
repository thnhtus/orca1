import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type EmulatorApi = PreloadApi['emulator']

const registration: NamespaceRegistration = {
  namespace: 'emulator',
  members: {
    onPaneFocus: (callback: Parameters<EmulatorApi['onPaneFocus']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<EmulatorApi['onPaneFocus']>[0]>[0]>(
        'emulator:paneFocus',
        callback
      ),
    onAutoAttach: (callback: Parameters<EmulatorApi['onAutoAttach']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<EmulatorApi['onAutoAttach']>[0]>[0]>(
        'emulator:autoAttach',
        callback
      ),
    startFrameStream: (args: Parameters<EmulatorApi['startFrameStream']>[0]) =>
      hostCall<Awaited<ReturnType<EmulatorApi['startFrameStream']>>>(
        'emulator.startFrameStream',
        args
      ),
    stopFrameStream: (args: Parameters<EmulatorApi['stopFrameStream']>[0]) =>
      hostCall<Awaited<ReturnType<EmulatorApi['stopFrameStream']>>>(
        'emulator.stopFrameStream',
        args
      ),
    onFrameStreamFrame: (
      callback: Parameters<EmulatorApi['onFrameStreamFrame']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<EmulatorApi['onFrameStreamFrame']>[0]>[0]>(
        'emulator:frameStreamFrame',
        callback
      ),
    onFrameStreamError: (
      callback: Parameters<EmulatorApi['onFrameStreamError']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<EmulatorApi['onFrameStreamError']>[0]>[0]>(
        'emulator:frameStreamError',
        callback
      ),
    startVideoStream: (args: Parameters<EmulatorApi['startVideoStream']>[0]) =>
      hostCall<Awaited<ReturnType<EmulatorApi['startVideoStream']>>>(
        'emulator.startVideoStream',
        args
      ),
    stopVideoStream: (args: Parameters<EmulatorApi['stopVideoStream']>[0]) =>
      hostCall<Awaited<ReturnType<EmulatorApi['stopVideoStream']>>>(
        'emulator.stopVideoStream',
        args
      ),
    onVideoStreamMeta: (callback: Parameters<EmulatorApi['onVideoStreamMeta']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<EmulatorApi['onVideoStreamMeta']>[0]>[0]>(
        'emulator:videoStreamMeta',
        callback
      ),
    sendScrcpyTouch: (touch: Parameters<EmulatorApi['sendScrcpyTouch']>[0]): void => {
      void hostCall<void>('emulator.sendScrcpyTouch', touch).catch(() => {})
    },
    sendScrcpyKeyboard: (input: Parameters<EmulatorApi['sendScrcpyKeyboard']>[0]) =>
      hostCall<Awaited<ReturnType<EmulatorApi['sendScrcpyKeyboard']>>>(
        'emulator.sendScrcpyKeyboard',
        input
      ),
    onVideoStreamFrame: (
      callback: Parameters<EmulatorApi['onVideoStreamFrame']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<EmulatorApi['onVideoStreamFrame']>[0]>[0]>(
        'emulator:videoStreamFrame',
        callback
      )
  }
}

export default registration
