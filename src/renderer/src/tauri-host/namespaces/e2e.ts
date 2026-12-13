import { createE2EConfig } from '../../../../shared/app-lifecycle/launch/e2e-config'
import { readInjectedE2EEnv } from '../injected'
import type { NamespaceRegistration } from '../namespace-registry'

function isEnvFlagEnabled(value: unknown): boolean {
  return value === true || value === 'true'
}

const exposeStore =
  import.meta.env?.MODE === 'e2e' || isEnvFlagEnabled(import.meta.env?.VITE_EXPOSE_STORE)

function readE2EConfig() {
  const injected = readInjectedE2EEnv()
  return createE2EConfig({
    headless: injected.headless,
    exposeStore,
    userDataDir: injected.userDataDir,
    terminalParkingDelayMs: injected.terminalParkingDelayMs,
    terminalRetentionLimit: injected.terminalRetentionLimit
  })
}

const registration: NamespaceRegistration = {
  namespace: 'e2e',
  members: {
    getConfig: () => readE2EConfig()
  },
  smoke: async () => {
    const config = readE2EConfig()
    return { e2eHeadless: config.headless, e2eExposeStore: config.exposeStore }
  }
}

export default registration
