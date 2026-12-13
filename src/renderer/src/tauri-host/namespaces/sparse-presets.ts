import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type SparsePresets = PreloadApi['sparsePresets']
type SparsePresetList = Awaited<ReturnType<SparsePresets['list']>>
type SparsePresetSave = Awaited<ReturnType<SparsePresets['save']>>

const registration: NamespaceRegistration = {
  namespace: 'sparsePresets',
  members: {
    // Why sort here: Electron ordered presets with `name.localeCompare`, and ICU collation is not
    // something the Rust host can reproduce.
    list: async (args: Parameters<SparsePresets['list']>[0]): Promise<SparsePresetList> =>
      (await hostCall<SparsePresetList>('sparsePresets.list', args)).sort((left, right) =>
        left.name.localeCompare(right.name)
      ),
    save: (args: Parameters<SparsePresets['save']>[0]): Promise<SparsePresetSave> =>
      hostCall('sparsePresets.save', args),
    remove: (args: Parameters<SparsePresets['remove']>[0]): Promise<void> =>
      hostCall('sparsePresets.remove', args),
    onChanged: (callback: (data: { repoId: string }) => void) =>
      hostSubscribe('sparsePresets:changed', callback)
  },
  smoke: async () => {
    const presets = await hostCall<SparsePresetList>('sparsePresets.list', {
      repoId: 'orca-smoke-unknown-repo'
    })
    return { sparsePresetsEmptyForUnknownRepo: presets.length === 0 }
  }
}

export default registration
