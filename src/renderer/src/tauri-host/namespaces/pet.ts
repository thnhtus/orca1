import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type PetApi = PreloadApi['pet']

async function readPetFile(
  id: string,
  fileName: string,
  kind?: 'image' | 'bundle'
): Promise<ArrayBuffer | null> {
  const bytes = await hostCall<number[] | null>('pet.read', { id, fileName, kind })
  if (!bytes) {
    return null
  }
  const buffer = new Uint8Array(bytes)
  return buffer.buffer.slice(buffer.byteOffset, buffer.byteOffset + buffer.byteLength)
}

const registration: NamespaceRegistration = {
  namespace: 'pet',
  members: {
    import: (): ReturnType<PetApi['import']> =>
      hostCall<Awaited<ReturnType<PetApi['import']>>>('pet.import'),
    importPetBundle: (): ReturnType<PetApi['importPetBundle']> =>
      hostCall<Awaited<ReturnType<PetApi['importPetBundle']>>>('pet.importPetBundle'),
    read: (id: string, fileName: string, kind?: 'image' | 'bundle') =>
      readPetFile(id, fileName, kind),
    delete: async (id: string, fileName: string, kind?: 'image' | 'bundle'): Promise<void> => {
      await hostCall<null>('pet.delete', { id, fileName, kind })
    }
  },
  smoke: async () => {
    const missing = await readPetFile(
      '00000000-0000-4000-8000-000000000000',
      '00000000-0000-4000-8000-000000000000.png',
      'image'
    )
    return { petMissingReturnsNull: missing === null }
  }
}

export default registration
