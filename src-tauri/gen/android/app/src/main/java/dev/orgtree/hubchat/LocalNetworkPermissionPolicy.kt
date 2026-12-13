package dev.orgtree.hubchat

/**
 * Pure policy for Android 17 (API 37+) ACCESS_LOCAL_NETWORK runtime permission state.
 * Kept free of Android framework types so unit tests run directly on the JVM.
 */
object LocalNetworkPermissionPolicy {
  const val MIN_SDK = 37
  const val PERMISSION = "android.permission.ACCESS_LOCAL_NETWORK"

  const val STATE_NOT_NEEDED = "not_needed"
  const val STATE_GRANTED = "granted"
  const val STATE_CAN_ASK = "can_ask"
  const val STATE_DENIED_PERMANENTLY = "denied_permanently"

  data class PrefsState(
    val askedBefore: Boolean,
    val lastPermanent: Boolean,
  )

  data class Outcome(
    val state: String,
    val prefs: PrefsState,
  )

  fun resolveState(
    sdkInt: Int,
    granted: Boolean,
    askedBefore: Boolean,
    shouldShowRationale: Boolean,
    hasActivity: Boolean,
    lastPermanent: Boolean = false,
  ): String {
    if (sdkInt < MIN_SDK) return STATE_NOT_NEEDED
    if (granted) return STATE_GRANTED
    if (!askedBefore) return STATE_CAN_ASK
    if (hasActivity) {
      return if (shouldShowRationale) STATE_CAN_ASK else STATE_DENIED_PERMANENTLY
    }
    return if (lastPermanent) STATE_DENIED_PERMANENTLY else STATE_CAN_ASK
  }

  fun onPermissionResult(
    sdkInt: Int,
    granted: Boolean,
    shouldShowRationale: Boolean,
  ): Outcome {
    if (sdkInt < MIN_SDK) {
      return Outcome(STATE_NOT_NEEDED, PrefsState(askedBefore = false, lastPermanent = false))
    }
    if (granted) {
      return Outcome(STATE_GRANTED, PrefsState(askedBefore = false, lastPermanent = false))
    }
    val state = if (shouldShowRationale) STATE_CAN_ASK else STATE_DENIED_PERMANENTLY
    return Outcome(
      state = state,
      prefs = PrefsState(askedBefore = true, lastPermanent = state == STATE_DENIED_PERMANENTLY),
    )
  }

  fun onChecked(
    sdkInt: Int,
    granted: Boolean,
    prefs: PrefsState,
    shouldShowRationale: Boolean,
    hasActivity: Boolean,
  ): Outcome {
    if (sdkInt < MIN_SDK) {
      return Outcome(STATE_NOT_NEEDED, PrefsState(askedBefore = false, lastPermanent = false))
    }
    if (granted) {
      return Outcome(STATE_GRANTED, PrefsState(askedBefore = false, lastPermanent = false))
    }
    val state = resolveState(
      sdkInt = sdkInt,
      granted = false,
      askedBefore = prefs.askedBefore,
      shouldShowRationale = shouldShowRationale,
      hasActivity = hasActivity,
      lastPermanent = prefs.lastPermanent,
    )
    val nextPrefs = if (hasActivity && prefs.askedBefore) {
      PrefsState(askedBefore = true, lastPermanent = state == STATE_DENIED_PERMANENTLY)
    } else {
      prefs
    }
    return Outcome(state, nextPrefs)
  }
}
