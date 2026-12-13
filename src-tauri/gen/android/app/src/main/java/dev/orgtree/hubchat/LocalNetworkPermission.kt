package dev.orgtree.hubchat

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat

/**
 * Android 17 (API 37+) runtime permission coordinator for ACCESS_LOCAL_NETWORK.
 * Never called at cold start; invoked only when checking or allowing a LAN hub.
 */
object LocalNetworkPermission {
  private const val PREFS = "hubchat"
  private const val KEY_ASKED = "asked_local_network"
  private const val KEY_PERMANENT = "local_network_permanent"
  private const val STATE_REQ = "hc_local_net_req"

  private val lock = Any()
  private var pendingRequestId: String? = null

  private fun readPrefs(context: Context): LocalNetworkPermissionPolicy.PrefsState {
    val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    return LocalNetworkPermissionPolicy.PrefsState(
      askedBefore = prefs.getBoolean(KEY_ASKED, false),
      lastPermanent = prefs.getBoolean(KEY_PERMANENT, false),
    )
  }

  private fun writePrefs(context: Context, prev: LocalNetworkPermissionPolicy.PrefsState, next: LocalNetworkPermissionPolicy.PrefsState) {
    if (prev == next) return
    context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
      .edit()
      .putBoolean(KEY_ASKED, next.askedBefore)
      .putBoolean(KEY_PERMANENT, next.lastPermanent)
      .apply()
  }

  /**
   * Current permission state without prompting.
   * Always returns "not_needed" on API < 37.
   */
  fun check(context: Context): String {
    if (Build.VERSION.SDK_INT < LocalNetworkPermissionPolicy.MIN_SDK) {
      return LocalNetworkPermissionPolicy.STATE_NOT_NEEDED
    }
    val granted = ContextCompat.checkSelfPermission(context, LocalNetworkPermissionPolicy.PERMISSION) ==
      PackageManager.PERMISSION_GRANTED
    val activity = MainActivity.currentActivity()?.takeIf { !it.isFinishing && !it.isDestroyed }
    val rationale = if (!granted && activity != null) {
      ActivityCompat.shouldShowRequestPermissionRationale(activity, LocalNetworkPermissionPolicy.PERMISSION)
    } else {
      false
    }
    val prev = readPrefs(context)
    val outcome = LocalNetworkPermissionPolicy.onChecked(
      sdkInt = Build.VERSION.SDK_INT,
      granted = granted,
      prefs = prev,
      shouldShowRationale = rationale,
      hasActivity = activity != null,
    )
    writePrefs(context, prev, outcome.prefs)
    return outcome.state
  }

  /**
   * Request ACCESS_LOCAL_NETWORK in context.
   * Returns a non-empty state synchronously when no system prompt is launched;
   * returns "" when the runtime permission dialog is dispatched on MainActivity
   * and will complete via ConnectionService.localNetworkPermissionResult.
   */
  fun request(context: Context, requestId: String): String {
    val current = check(context)
    if (current != LocalNetworkPermissionPolicy.STATE_CAN_ASK) {
      return current
    }
    val activity = MainActivity.currentActivity()?.takeIf { !it.isFinishing && !it.isDestroyed }
      ?: return current
    activity.runOnUiThread { beginOnMain(activity, requestId) }
    return ""
  }

  private fun beginOnMain(activity: MainActivity, requestId: String) {
    val appCtx = activity.applicationContext
    if (activity.isFinishing || activity.isDestroyed) {
      ConnectionService.localNetworkPermissionResult(requestId, check(appCtx))
      return
    }
    val current = check(appCtx)
    if (current != LocalNetworkPermissionPolicy.STATE_CAN_ASK) {
      ConnectionService.localNetworkPermissionResult(requestId, current)
      return
    }
    val superseded = synchronized(lock) {
      val prev = pendingRequestId
      pendingRequestId = requestId
      prev
    }
    if (superseded != null && superseded != requestId) {
      ConnectionService.localNetworkPermissionResult(superseded, LocalNetworkPermissionPolicy.STATE_CAN_ASK)
    }
    try {
      activity.requestLocalNetworkPermission()
    } catch (_: Exception) {
      val cleared = synchronized(lock) {
        if (pendingRequestId == requestId) {
          pendingRequestId = null
          true
        } else {
          false
        }
      }
      if (cleared) {
        ConnectionService.localNetworkPermissionResult(requestId, check(appCtx))
      }
    }
  }

  fun onPermissionResult(activity: MainActivity, granted: Boolean) {
    val appCtx = activity.applicationContext
    val rationale = if (granted) {
      false
    } else {
      ActivityCompat.shouldShowRequestPermissionRationale(activity, LocalNetworkPermissionPolicy.PERMISSION)
    }
    val prev = readPrefs(appCtx)
    val outcome = LocalNetworkPermissionPolicy.onPermissionResult(
      sdkInt = Build.VERSION.SDK_INT,
      granted = granted,
      shouldShowRationale = rationale,
    )
    writePrefs(appCtx, prev, outcome.prefs)
    val reqId = synchronized(lock) {
      val id = pendingRequestId
      pendingRequestId = null
      id
    } ?: return
    ConnectionService.localNetworkPermissionResult(reqId, outcome.state)
  }

  fun saveState(outState: Bundle) {
    synchronized(lock) {
      pendingRequestId?.let { outState.putString(STATE_REQ, it) }
    }
  }

  fun restoreState(savedInstanceState: Bundle?) {
    if (savedInstanceState == null) return
    val req = savedInstanceState.getString(STATE_REQ) ?: return
    synchronized(lock) {
      if (pendingRequestId == null) {
        pendingRequestId = req
      }
    }
  }

  fun onActivityFinishing(context: Context) {
    val reqId = synchronized(lock) {
      val id = pendingRequestId
      pendingRequestId = null
      id
    } ?: return
    ConnectionService.localNetworkPermissionResult(reqId, check(context.applicationContext))
  }
}
