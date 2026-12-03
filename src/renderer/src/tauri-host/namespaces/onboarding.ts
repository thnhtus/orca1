import type { OnboardingState } from '../../../../shared/onboarding/onboarding-state-types'
import type { PreloadApi } from '../../../../preload/api-types'
import {
  getDefaultOnboardingState,
  ONBOARDING_FLOW_VERSION
} from '../../../../shared/onboarding/onboarding-defaults'
import { sanitizeOnboardingUpdate } from '../../../../shared/onboarding/onboarding-normalization'
import {
  chatUiLaunchTipVariant,
  parseChatUiLaunchTipAudience,
  type ChatUiLaunchTipVariant
} from '../../../../shared/feature-education/chat-ui-launch-tip-audience'
import { hostCall } from '../host-call'
import type { NamespaceRegistration } from '../namespace-registry'

type OnboardingUpdates = Parameters<PreloadApi['onboarding']['update']>[0]

/** The host stores the raw row; defaults, clamping and merge order stay in shared TS. */
async function readStoredOnboarding(): Promise<OnboardingState> {
  const defaults = getDefaultOnboardingState()
  const stored = await hostCall<Partial<OnboardingState>>('onboarding.get')
  return {
    ...defaults,
    ...stored,
    checklist: { ...defaults.checklist, ...stored.checklist }
  }
}

/** Mirrors `updateOnboarding`: sanitize the untyped updates, merge, then persist the whole row. */
async function updateOnboarding(updates: OnboardingUpdates): Promise<OnboardingState> {
  const current = await readStoredOnboarding()
  const sanitized = sanitizeOnboardingUpdate(updates)
  const next: OnboardingState = {
    ...current,
    ...sanitized,
    checklist: { ...current.checklist, ...sanitized.checklist },
    flowVersion: sanitized.flowVersion ?? current.flowVersion ?? ONBOARDING_FLOW_VERSION
  }
  await hostCall('onboarding.setDocument', { document: next })
  return next
}

async function getChatUiLaunchTipVariant(): Promise<ChatUiLaunchTipVariant> {
  const audience = await hostCall<unknown>('onboarding.getChatUiLaunchTipAudience')
  return chatUiLaunchTipVariant(parseChatUiLaunchTipAudience(audience))
}

const registration: NamespaceRegistration = {
  namespace: 'onboarding',
  members: {
    get: () => readStoredOnboarding(),
    update: (updates: OnboardingUpdates) => updateOnboarding(updates),
    getChatUiLaunchTipVariant: () => getChatUiLaunchTipVariant()
  },
  smoke: async () => ({
    chatUiLaunchTipVariant: await getChatUiLaunchTipVariant()
  })
}

export default registration
