package dev.orgtree.hubchat

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LocalNetworkPermissionPolicyTest {
  @Test fun apiBelow37AlwaysReportsNotNeededEvenWhenCheckSelfPermissionIsDenied() {
    for (sdk in listOf(24, 33, 35, 36)) {
      assertEquals(
        LocalNetworkPermissionPolicy.STATE_NOT_NEEDED,
        LocalNetworkPermissionPolicy.resolveState(
          sdkInt = sdk,
          granted = false,
          askedBefore = false,
          shouldShowRationale = false,
          hasActivity = true,
        ),
      )
      assertEquals(
        LocalNetworkPermissionPolicy.STATE_NOT_NEEDED,
        LocalNetworkPermissionPolicy.resolveState(
          sdkInt = sdk,
          granted = false,
          askedBefore = true,
          shouldShowRationale = false,
          hasActivity = true,
          lastPermanent = true,
        ),
      )
    }
  }

  @Test fun api37FreshInstallReportsCanAsk() {
    assertEquals(
      LocalNetworkPermissionPolicy.STATE_CAN_ASK,
      LocalNetworkPermissionPolicy.resolveState(
        sdkInt = 37,
        granted = false,
        askedBefore = false,
        shouldShowRationale = false,
        hasActivity = true,
      ),
    )
    assertEquals(
      LocalNetworkPermissionPolicy.STATE_CAN_ASK,
      LocalNetworkPermissionPolicy.resolveState(
        sdkInt = 38,
        granted = false,
        askedBefore = false,
        shouldShowRationale = false,
        hasActivity = false,
      ),
    )
  }

  @Test fun api37GrantedReportsGrantedAndClearsPriorDenialPrefs() {
    val checked = LocalNetworkPermissionPolicy.onChecked(
      sdkInt = 37,
      granted = true,
      prefs = LocalNetworkPermissionPolicy.PrefsState(askedBefore = true, lastPermanent = true),
      shouldShowRationale = false,
      hasActivity = true,
    )
    assertEquals(LocalNetworkPermissionPolicy.STATE_GRANTED, checked.state)
    assertFalse("granting clears askedBefore so future revocation can re-ask", checked.prefs.askedBefore)
    assertFalse("granting clears lastPermanent", checked.prefs.lastPermanent)
  }

  @Test fun api37SoftAndPermanentDenialTransitions() {
    // 1st "Don't allow": rationale=true -> still can_ask, records askedBefore=true, lastPermanent=false.
    val soft = LocalNetworkPermissionPolicy.onPermissionResult(
      sdkInt = 37,
      granted = false,
      shouldShowRationale = true,
    )
    assertEquals(LocalNetworkPermissionPolicy.STATE_CAN_ASK, soft.state)
    assertTrue(soft.prefs.askedBefore)
    assertFalse(soft.prefs.lastPermanent)

    // Subsequent live check with activity and rationale=true remains can_ask.
    assertEquals(
      LocalNetworkPermissionPolicy.STATE_CAN_ASK,
      LocalNetworkPermissionPolicy.resolveState(
        sdkInt = 37,
        granted = false,
        askedBefore = soft.prefs.askedBefore,
        shouldShowRationale = true,
        hasActivity = true,
        lastPermanent = soft.prefs.lastPermanent,
      ),
    )

    // 2nd "Don't allow": rationale=false -> denied_permanently, records lastPermanent=true.
    val perm = LocalNetworkPermissionPolicy.onPermissionResult(
      sdkInt = 37,
      granted = false,
      shouldShowRationale = false,
    )
    assertEquals(LocalNetworkPermissionPolicy.STATE_DENIED_PERMANENTLY, perm.state)
    assertTrue(perm.prefs.askedBefore)
    assertTrue(perm.prefs.lastPermanent)

    // Background/no-activity check preserves denied_permanently without flickering back to can_ask.
    assertEquals(
      LocalNetworkPermissionPolicy.STATE_DENIED_PERMANENTLY,
      LocalNetworkPermissionPolicy.resolveState(
        sdkInt = 37,
        granted = false,
        askedBefore = perm.prefs.askedBefore,
        shouldShowRationale = false,
        hasActivity = false,
        lastPermanent = perm.prefs.lastPermanent,
      ),
    )

    // Returning from Settings after enabling Nearby devices resolves to granted and resets prefs.
    val resumed = LocalNetworkPermissionPolicy.onChecked(
      sdkInt = 37,
      granted = true,
      prefs = perm.prefs,
      shouldShowRationale = false,
      hasActivity = true,
    )
    assertEquals(LocalNetworkPermissionPolicy.STATE_GRANTED, resumed.state)
    assertFalse(resumed.prefs.askedBefore)
    assertFalse(resumed.prefs.lastPermanent)
  }

  @Test fun backgroundCheckAfterSoftDenialPreservesCanAsk() {
    assertEquals(
      LocalNetworkPermissionPolicy.STATE_CAN_ASK,
      LocalNetworkPermissionPolicy.resolveState(
        sdkInt = 37,
        granted = false,
        askedBefore = true,
        shouldShowRationale = false,
        hasActivity = false,
        lastPermanent = false,
      ),
    )
  }
}
