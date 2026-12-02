import type { PersistedState } from '../../orca-profiles/persisted-state-types'
import {
  compareFeatureInteractionUsageBuckets,
  getFeatureInteractionUsageBucket
} from './feature-interaction-usage-buckets'
import { getFeatureInteractionCategory } from './feature-interaction-categories'
import {
  normalizeFeatureInteractions,
  normalizeFeatureInteractionTelemetryBuckets
} from './feature-interactions'
import type { FeatureInteractionId } from './feature-interaction-catalog'

export type FeatureInteractionRecording = {
  featureInteractions: NonNullable<PersistedState['ui']['featureInteractions']>
  telemetryBuckets: NonNullable<PersistedState['featureInteractionTelemetryBuckets']>
  isFirstInteraction: boolean
  /** Non-null only when this interaction crossed a usage bucket this profile never reported. */
  telemetryEvent: {
    feature_id: FeatureInteractionId
    feature_category: string
    count_bucket: string
    bucket_source: 'observed_existing' | 'crossed_now'
  } | null
}

/** Host-agnostic counting for `ui.recordFeatureInteraction`; both hosts emit the same buckets. */
export function recordFeatureInteractionCounts(args: {
  featureInteractions: PersistedState['ui']['featureInteractions']
  telemetryBuckets: PersistedState['featureInteractionTelemetryBuckets']
  id: FeatureInteractionId
  now: number
}): FeatureInteractionRecording {
  const featureInteractions = normalizeFeatureInteractions(args.featureInteractions)
  const telemetryBuckets = normalizeFeatureInteractionTelemetryBuckets(args.telemetryBuckets)
  const existing = featureInteractions[args.id]
  const previousCount = existing?.interactionCount ?? 0
  const nextCount = previousCount + 1
  const previousBucket = getFeatureInteractionUsageBucket(previousCount)
  const nextBucket = getFeatureInteractionUsageBucket(nextCount)
  const lastEmittedBucket = telemetryBuckets[args.id] ?? null
  const shouldEmit =
    nextBucket !== null &&
    (lastEmittedBucket === null ||
      compareFeatureInteractionUsageBuckets(nextBucket, lastEmittedBucket) > 0)

  return {
    featureInteractions: {
      ...featureInteractions,
      [args.id]: {
        firstInteractedAt: existing?.firstInteractedAt ?? args.now,
        interactionCount: nextCount
      }
    },
    telemetryBuckets: shouldEmit
      ? { ...telemetryBuckets, [args.id]: nextBucket }
      : telemetryBuckets,
    isFirstInteraction: existing === undefined,
    telemetryEvent:
      shouldEmit && nextBucket !== null
        ? {
            feature_id: args.id,
            feature_category: getFeatureInteractionCategory(args.id),
            count_bucket: nextBucket,
            // Why: counting an already-saved interaction reports an observation, not a crossing.
            bucket_source:
              lastEmittedBucket === null && previousBucket !== null && previousBucket === nextBucket
                ? 'observed_existing'
                : 'crossed_now'
          }
        : null
  }
}
