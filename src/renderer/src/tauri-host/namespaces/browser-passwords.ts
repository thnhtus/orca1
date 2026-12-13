import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type BrowserPasswordsApi = PreloadApi['browserPasswords']

const registration: NamespaceRegistration = {
  namespace: 'browserPasswords',
  members: {
    getStatus: (args: Parameters<BrowserPasswordsApi['getStatus']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['getStatus']>>>(
        'browserPasswords.getStatus',
        args
      ),
    list: (args: Parameters<BrowserPasswordsApi['list']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['list']>>>('browserPasswords.list', args),
    getEntryDetails: (args: Parameters<BrowserPasswordsApi['getEntryDetails']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['getEntryDetails']>>>(
        'browserPasswords.getEntryDetails',
        args
      ),
    addEntry: (args: Parameters<BrowserPasswordsApi['addEntry']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['addEntry']>>>(
        'browserPasswords.addEntry',
        args
      ),
    updateEntry: (args: Parameters<BrowserPasswordsApi['updateEntry']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['updateEntry']>>>(
        'browserPasswords.updateEntry',
        args
      ),
    deleteAll: (args: Parameters<BrowserPasswordsApi['deleteAll']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['deleteAll']>>>(
        'browserPasswords.deleteAll',
        args
      ),
    copyPassword: (args: Parameters<BrowserPasswordsApi['copyPassword']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['copyPassword']>>>(
        'browserPasswords.copyPassword',
        args
      ),
    deleteEntry: (args: Parameters<BrowserPasswordsApi['deleteEntry']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['deleteEntry']>>>(
        'browserPasswords.deleteEntry',
        args
      ),
    listNever: (args: Parameters<BrowserPasswordsApi['listNever']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['listNever']>>>(
        'browserPasswords.listNever',
        args
      ),
    removeNever: (args: Parameters<BrowserPasswordsApi['removeNever']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['removeNever']>>>(
        'browserPasswords.removeNever',
        args
      ),
    importCsv: (args: Parameters<BrowserPasswordsApi['importCsv']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['importCsv']>>>(
        'browserPasswords.importCsv',
        args
      ),
    importFromBrowser: (args: Parameters<BrowserPasswordsApi['importFromBrowser']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['importFromBrowser']>>>(
        'browserPasswords.importFromBrowser',
        args
      ),
    respondSavePrompt: (response: Parameters<BrowserPasswordsApi['respondSavePrompt']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['respondSavePrompt']>>>(
        'browserPasswords.respondSavePrompt',
        response
      ),
    fillLogin: (args: Parameters<BrowserPasswordsApi['fillLogin']>[0]) =>
      hostCall<Awaited<ReturnType<BrowserPasswordsApi['fillLogin']>>>(
        'browserPasswords.fillLogin',
        args
      ),
    onSavePrompt: (callback: Parameters<BrowserPasswordsApi['onSavePrompt']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<BrowserPasswordsApi['onSavePrompt']>[0]>[0]>(
        'browserPasswords:savePrompt',
        callback
      ),
    onSavePromptClosed: (
      callback: Parameters<BrowserPasswordsApi['onSavePromptClosed']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<BrowserPasswordsApi['onSavePromptClosed']>[0]>[0]>(
        'browserPasswords:savePromptClosed',
        callback
      ),
    onFieldFocus: (callback: Parameters<BrowserPasswordsApi['onFieldFocus']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<BrowserPasswordsApi['onFieldFocus']>[0]>[0]>(
        'browserPasswords:fieldFocus',
        callback
      ),
    onFieldBlur: (callback: Parameters<BrowserPasswordsApi['onFieldBlur']>[0]): (() => void) =>
      hostSubscribe<Parameters<Parameters<BrowserPasswordsApi['onFieldBlur']>[0]>[0]>(
        'browserPasswords:fieldBlur',
        callback
      )
  }
}

export default registration
