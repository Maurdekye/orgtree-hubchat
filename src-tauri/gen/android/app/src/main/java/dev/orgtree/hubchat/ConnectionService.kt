package dev.orgtree.hubchat

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.provider.OpenableColumns
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import java.util.concurrent.TimeUnit

/**
 * Keeps Hubchat's hub connection alive in the background (design D6: a
 * persistent "connection" notification, the default). The hub connection
 * itself runs in Rust (hubchat_lib); this service only owns the process
 * lifetime and posts notifications on the core's behalf. It starts the core
 * itself, so a START_STICKY restart without any activity still reconnects.
 * With "Stay connected" off there is no service: CheckWorker runs a check
 * about every 15 minutes instead. With push on there is none either: push
 * wakes the core, and the same check runs as a backup.
 */
class ConnectionService : Service() {
  companion object {
    @JvmStatic
    fun updateShortcuts(owner: String, json: String): String =
      appContext?.let { LauncherShortcuts.update(it, owner, json) } ?: "Android is starting"
    @JvmStatic
    fun updateShortcutTheme(value: String): String {
      val ctx = appContext ?: return "Android is starting"
      val prefs = ctx.getSharedPreferences("launcher-avatar", Context.MODE_PRIVATE)
      val dark = value == "dark"
      if (prefs.getBoolean("dark", true) == dark) return ""
      prefs.edit().putBoolean("dark", dark).apply()
      return "changed"
    }
    // The background notification shows no badge, so the app icon counts
    // messages only (user 2026-10-09 23:08Z). Android keeps a channel's
    // settings once it exists, so the badge-free channel has a new id and
    // the old one is deleted.
    const val CHANNEL_CONNECTION = "background"
    private const val CHANNEL_CONNECTION_OLD = "connection"
    const val CHANNEL_MESSAGES = "messages"
    private const val ONGOING_ID = 1
    private const val PREFS = "hubchat"
    private const val KEY_STAY = "stay_connected"
    private const val WORK = "hubchat-check"

    /** The service runs (the ongoing notification belongs to it). */
    @Volatile private var running = false
    /** The core's latest status line, for an ongoing notification posted later. */
    @Volatile private var lastStatus: String? = null

    @Volatile private var appContext: Context? = null

    init {
      System.loadLibrary("hubchat_lib")
    }

    /** Rust entry: start the hub core once per process (idempotent). */
    @JvmStatic external fun startCore(dataDir: String)

    /** Rust entry: one check (design D6); blocks, so never on the main thread. */
    @JvmStatic external fun checkNow(timeoutSecs: Int): Boolean
    /** Whether the user has given access to the microphone ("" when it can't be told). Without it Android asks as soon as
     *  the page opens the microphone. */
    @JvmStatic fun microphoneAllowed(): String =
      appContext?.let {
        if (ContextCompat.checkSelfPermission(it, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) "1" else "0"
      } ?: ""
    /** `of`: the conversation the answered notification was of (a thread's `Thread.of`; empty for a plain chat). */
    @JvmStatic external fun queueNotificationReply(owner: String, id: String, peer: String, body: String, of: String): String
    @JvmStatic external fun checkNotificationReply(owner: String, id: String, peer: String, timeoutSecs: Int): String
    @JvmStatic external fun pushWork(action: String, capability: String): String
    @JvmStatic external fun fileServiceChanged()
    fun isRunning(): Boolean = running
    @JvmStatic fun fileBackgroundCovered(): String = if (running || TransferService.running) "1" else "0"
    @JvmStatic fun appVisible(): String = if (MainActivity.inFront) "1" else "0"
    @JvmStatic fun setFileWork(on: String) { appContext?.let { TransferService.work(it, on == "1") } }
    @JvmStatic fun fileBackgroundHint(): String = TransferService.backgroundHint()
    @JvmStatic external fun pushModeChanged()
    @JvmStatic external fun pushForeground(on: String)
    @JvmStatic external fun photoCaptureResult(requestId: String, status: String, payload: String)
    @JvmStatic external fun localNetworkPermissionResult(requestId: String, state: String)

    @JvmStatic fun localNetworkPermission(): String =
      appContext?.let { LocalNetworkPermission.check(it) } ?: LocalNetworkPermissionPolicy.STATE_NOT_NEEDED

    @JvmStatic fun requestLocalNetworkPermission(requestId: String): String =
      appContext?.let { LocalNetworkPermission.request(it, requestId) } ?: LocalNetworkPermissionPolicy.STATE_NOT_NEEDED

    @JvmStatic fun isPushActive(): String =
      if (appContext?.let { PushController.cachedActive(it) } == true) "1" else "0"
    @JvmStatic fun pushState(): String = appContext?.let { PushController.state(it) } ?: "{}"
    @JvmStatic fun setPush(on: String, distributor: String): String =
      appContext?.let { PushController.set(it, on == "1", distributor) } ?: "Hubchat is still starting."
    @JvmStatic fun refreshPush() { appContext?.let { PushController.refresh(it) } }
    /** Called from Rust (hubchat_core::tls): the certificate authorities this device trusts.
     *  An exception (the store can't be read) reaches Rust as "not now". */
    @JvmStatic fun trustedRoots(): String = TrustedRoots.read()

    /** What the core needs before it runs without the service. */
    fun attach(ctx: Context) {
      appContext = ctx.applicationContext
      channels(ctx)
      startCore(ctx.filesDir.absolutePath)
      NotificationReplies.recover(ctx)
    }

    fun stayConnected(ctx: Context): Boolean =
      ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getBoolean(KEY_STAY, true)

    /** Called from Rust: "1" when Hubchat stays connected (the default). */
    @JvmStatic
    fun isStayConnected(): String {
      val ctx = appContext ?: return "1"
      return if (stayConnected(ctx)) "1" else "0"
    }

    /** Called from Rust when the user flips Settings › Notifications › Stay connected. */
    @JvmStatic
    fun setStayConnected(on: String) {
      val ctx = appContext ?: return
      ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putBoolean(KEY_STAY, on == "1").apply()
      start(ctx)
    }

    private fun schedule(ctx: Context) {
      val req = PeriodicWorkRequestBuilder<CheckWorker>(15, TimeUnit.MINUTES)
        .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
        .build()
      WorkManager.getInstance(ctx).enqueueUniquePeriodicWork(WORK, ExistingPeriodicWorkPolicy.KEEP, req)
    }

    /** Message notifications form a group of their own, with its summary
     *  (user 2026-10-09 06:19Z): Android 16 otherwise folds a message into
     *  one group with the "connected" notification, and the first tap on it
     *  only unfolds that group. With one chat waiting, Android shows its
     *  notification alone, so one tap opens it. */
    private const val GROUP_MESSAGES = "dev.orgtree.hubchat.MESSAGES"
    private const val MESSAGE_ID = 2
    private const val SUMMARY_TAG = "messages-summary"

    /** Called from Rust (any thread) when a message arrives. */
    @JvmStatic
    fun notifyMessage(title: String, body: String, peer: String, owner: String, of: String, avatar: String): Unit = synchronized(NotificationReplies) {
      val ctx = appContext ?: return
      // One notification per chat (replaced as new messages arrive); tapping
      // it opens that chat.
      val intent = Intent(ctx, MainActivity::class.java)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        .setData(Uri.Builder().scheme("hubchat-notification").authority("chat").appendPath(owner).appendPath(peer).build())
        .putExtra("peer", peer)
      val open = PendingIntent.getActivity(
        ctx, peer.hashCode(), intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
      val token = java.util.UUID.randomUUID().toString()
      val nm = ctx.getSystemService(NotificationManager::class.java)
      val previous = nm.activeNotifications.firstOrNull { it.id == MESSAGE_ID && it.tag == peer }?.notification
      // an episode is one conversation's: a notification of a thread that took the name starts a new one, so a
      // reply to the thread before can neither update nor dismiss it
      val sameConversation = (previous?.extras?.getString(NotificationReplies.OF) ?: "") == of
      val actionToken = replyActionToken(owner, previous?.extras?.getString(NotificationReplies.OWNER),
        if (sameConversation) previous?.extras?.getString(NotificationReplies.ACTION_TOKEN) else null, token)
      val builder = NotificationCompat.Builder(ctx, CHANNEL_MESSAGES)
        .setSmallIcon(R.drawable.ic_stat_hubchat)
        .setContentTitle(title)
        .setContentText(body)
        .setStyle(NotificationCompat.BigTextStyle().bigText(body))
        .setCategory(NotificationCompat.CATEGORY_MESSAGE)
        .setPriority(NotificationCompat.PRIORITY_HIGH)
        .setGroup(GROUP_MESSAGES)
        .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
        .setAutoCancel(true)
        .setContentIntent(open)
      NoticeConversation.apply(ctx, builder, title, body, intent, avatar)
      if (owner.isNotEmpty()) {
        builder.addExtras(android.os.Bundle().apply {
          putString(NotificationReplies.TOKEN, token)
          putString(NotificationReplies.ACTION_TOKEN, actionToken)
          putString(NotificationReplies.OWNER, owner)
          putString(NotificationReplies.OF, of)
        })
        // the reply action carries which conversation this notification is of: a thread can go and another take
        // its name before the reply is typed or its saved work runs
        builder.addAction(NotificationReplies.action(ctx, owner, peer, actionToken, of))
      }
      val n = builder.build()
      nm.notify(peer, MESSAGE_ID, n)
      summary(ctx, nm)
      android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({ LauncherShortcuts.tidy(ctx) }, 5000)
    }

    /** Stable per-message/episode tag; never cleared by read receipts. */
    @JvmStatic
    fun notifyTransferFailure(key: String, title: String, body: String, peer: String, replay: String): String {
      val ctx = appContext ?: return "not ready"
      return try {
        val nm = ctx.getSystemService(NotificationManager::class.java)
        // Respect the user's OS notification permission without retrying forever.
        if (!nm.areNotificationsEnabled()) return ""
        val intent = Intent(ctx, MainActivity::class.java)
          .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
          .setAction("dev.orgtree.hubchat.transfer." + key)
          .putExtra("peer", peer)
        val open = PendingIntent.getActivity(ctx, 3, intent,
          PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val n = NotificationCompat.Builder(ctx, CHANNEL_MESSAGES)
          .setSmallIcon(R.drawable.ic_stat_hubchat)
          .setContentTitle(title).setContentText(body)
          .setStyle(NotificationCompat.BigTextStyle().bigText(body))
          .setCategory(NotificationCompat.CATEGORY_ERROR)
          .setPriority(NotificationCompat.PRIORITY_HIGH)
          .setOnlyAlertOnce(true).setSilent(replay == "1")
          .setAutoCancel(true).setContentIntent(open).build()
        nm.notify(key, 3, n)
        ""
      } catch (_: Exception) { "notice failed" }
    }

    /** The message group's summary, shown by Android when two or more chats
     *  are waiting; silent (the chats' own notifications alert). Tapping it
     *  opens Hubchat. */
    private fun summary(ctx: Context, nm: NotificationManager) {
      val open = PendingIntent.getActivity(
        ctx, 0, Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
      val s = NotificationCompat.Builder(ctx, CHANNEL_MESSAGES)
        .setSmallIcon(R.drawable.ic_stat_hubchat)
        .setContentTitle("New messages")
        .setCategory(NotificationCompat.CATEGORY_MESSAGE)
        .setGroup(GROUP_MESSAGES)
        .setGroupSummary(true)
        .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
        .setSilent(true)
        .setAutoCancel(true)
        .setContentIntent(open)
        .build()
      nm.notify(SUMMARY_TAG, MESSAGE_ID, s)
    }

    /** Called from Rust when a chat has nothing unread any more (read here
     *  or on another device): its message notification goes, and the
     *  group's summary with the last of them. */
    @JvmStatic
    fun clearMessage(peer: String) = synchronized(NotificationReplies) {
      val ctx = appContext ?: return
      val nm = ctx.getSystemService(NotificationManager::class.java)
      nm.cancel(peer, MESSAGE_ID)
      val left = nm.activeNotifications.any { it.id == MESSAGE_ID && it.tag != null && it.tag != SUMMARY_TAG && it.tag != peer }
      if (!left) nm.cancel(SUMMARY_TAG, MESSAGE_ID)
    }

    /** Called from Rust: open a content:// URI read-only; returns a detached fd or -1. */
    @JvmStatic
    fun openFd(uri: String): Int {
      val ctx = appContext ?: return -1
      return try {
        ctx.contentResolver.openFileDescriptor(Uri.parse(uri), "r")?.detachFd() ?: -1
      } catch (e: Exception) {
        -1
      }
    }

    /** The chat a tapped notification asked for; the UI takes it once. */
    @Volatile var pendingPeer: String = ""

    /** A hubchat:// link the system opened us with; the UI takes it once. */
    @Volatile var pendingLink: String = ""

    /** A .mailhub-invite file opened via ACTION_VIEW or ACTION_SEND (JSON payload); memory only, taken once. */
    @Volatile var pendingInviteFile: String = ""

    private const val MAX_INVITE_FILE_BYTES = 16 * 1024

    @JvmStatic
    fun takePendingLink(): String {
      val l = pendingLink
      pendingLink = ""
      return l
    }

    @JvmStatic
    fun takePendingInviteFile(): String {
      val f = pendingInviteFile
      pendingInviteFile = ""
      return f
    }

    /**
     * Read a .mailhub-invite file from an ACTION_VIEW or ACTION_SEND intent immediately
     * while Android's temporary URI grant is active, storing only in volatile memory.
     */
    fun captureInviteIntent(ctx: Context, intent: Intent): Boolean {
      val action = intent.action ?: return false
      if (action != Intent.ACTION_VIEW && action != Intent.ACTION_SEND) return false
      val uri: Uri? = when (action) {
        Intent.ACTION_VIEW -> intent.data?.takeIf { it.scheme == "content" || it.scheme == "file" }
        Intent.ACTION_SEND -> if (Build.VERSION.SDK_INT >= 33) {
          intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
        } else {
          @Suppress("DEPRECATION")
          intent.getParcelableExtra(Intent.EXTRA_STREAM) as? Uri
        }
        else -> null
      }
      if (uri != null) {
        val name = queryDisplayName(ctx, uri) ?: uri.lastPathSegment ?: "invite.mailhub-invite"
        val mime = (intent.type ?: ctx.contentResolver.getType(uri) ?: "").lowercase()
        val looksLikeInvite = name.lowercase().endsWith(".mailhub-invite") ||
          mime == "application/vnd.orgtree.mailhub-invite+json" ||
          action == Intent.ACTION_SEND ||
          mime == "application/json" ||
          mime == "application/octet-stream" ||
          mime == "text/plain"
        if (!looksLikeInvite) return false
        pendingInviteFile = readInviteUriBounded(ctx, uri, name)
        return true
      }
      if (action == Intent.ACTION_SEND) {
        val sharedText = intent.getStringExtra(Intent.EXTRA_TEXT) ?: return false
        if (sharedText.contains("mhi1_") && sharedText.toByteArray(Charsets.UTF_8).size <= MAX_INVITE_FILE_BYTES) {
          pendingInviteFile = org.json.JSONObject()
            .put("text", sharedText)
            .put("name", "shared.mailhub-invite")
            .toString()
          return true
        }
      }
      return false
    }

    private fun queryDisplayName(ctx: Context, uri: Uri): String? {
      if (uri.scheme != "content") return uri.lastPathSegment
      return try {
        ctx.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
          if (c.moveToFirst()) c.getString(0)?.takeIf { it.isNotBlank() } else null
        }
      } catch (_: Exception) {
        null
      }
    }

    private fun readInviteUriBounded(ctx: Context, uri: Uri, name: String): String {
      return try {
        val stream = ctx.contentResolver.openInputStream(uri)
          ?: return org.json.JSONObject()
            .put("error", "Couldn't open the invite file.")
            .put("name", name)
            .toString()
        stream.use { input ->
          val out = java.io.ByteArrayOutputStream()
          val buf = ByteArray(4096)
          var total = 0
          while (true) {
            val n = input.read(buf)
            if (n <= 0) break
            total += n
            if (total > MAX_INVITE_FILE_BYTES) {
              return org.json.JSONObject()
                .put("error", "Invite file is too large (maximum 16 KiB).")
                .put("name", name)
                .toString()
            }
            out.write(buf, 0, n)
          }
          val text = String(out.toByteArray(), Charsets.UTF_8)
          org.json.JSONObject()
            .put("text", text)
            .put("name", name)
            .toString()
        }
      } catch (_: Exception) {
        org.json.JSONObject()
          .put("error", "Couldn't read the invite file.")
          .put("name", name)
          .toString()
      }
    }

    @JvmStatic
    fun takePendingPeer(): String {
      val p = pendingPeer
      pendingPeer = ""
      return p
    }

    /** Completed attachment tap: return a short error for the page's toast. */
    @JvmStatic
    fun openDownload(source: String, name: String): String {
      val ctx = appContext ?: return "Android is still starting. Try again."
      return DownloadOpener.open(ctx, source, name)
    }

    /** Composer "Take a photo": dispatch to MainActivity; result returns via photoCaptureResult. */
    @JvmStatic
    fun takePhoto(requestId: String): String = PhotoCapture.start(requestId)

    /** Sync camera capture URIs currently referenced by unsent drafts and in-flight sends. */
    @JvmStatic
    fun setDraftCameraCaptures(uris: String, sendingUris: String) {
      appContext?.let { PhotoCapture.setDraftCaptures(it, uris, sendingUris) }
    }

    /** Release a camera cache capture once send staging owns its immutable copy. */
    @JvmStatic
    fun releaseCameraCapture(uri: String) {
      appContext?.let { PhotoCapture.releaseCapture(it, uri) }
    }

    /**
     * Called from Rust after a download: copy the file into the shared
     * Downloads collection (Android 10+) so other apps and the Files app see
     * it. Returns the new content:// URI, or "" to keep the private copy.
     */
    @JvmStatic
    fun publishTransfer(key: String, path: String, name: String): String {
      val ctx = appContext ?: return org.json.JSONObject().put("error", "Android is not ready to save the file").toString()
      return try {
        org.json.JSONObject().put("location", DownloadPublisher.publish(ctx, key, path, name)).toString()
      } catch (e: Exception) {
        org.json.JSONObject().put("error", DownloadPublisher.failure(e)).toString()
      }
    }

    @JvmStatic
    fun transferAbandoned(key: String, source: String, root: String): String {
      val ctx = appContext ?: return "not ready"
      return try { DownloadPublisher.abandoned(ctx, key, source, root); "" }
        catch (_: Exception) { "cleanup failed" }
    }

    @JvmStatic
    fun transferPublished(key: String) {
      appContext?.let { DownloadPublisher.committed(it, key) }
    }

    @JvmStatic
    fun publishDownload(path: String, name: String): String {
      val ctx = appContext ?: return ""
      if (Build.VERSION.SDK_INT < 29) return ""
      return try {
        val values = android.content.ContentValues().apply {
          put(android.provider.MediaStore.Downloads.DISPLAY_NAME, name)
          put(android.provider.MediaStore.Downloads.IS_PENDING, 1)
        }
        val coll = android.provider.MediaStore.Downloads.getContentUri(android.provider.MediaStore.VOLUME_EXTERNAL_PRIMARY)
        val uri = ctx.contentResolver.insert(coll, values) ?: return ""
        ctx.contentResolver.openOutputStream(uri)?.use { out ->
          java.io.File(path).inputStream().use { it.copyTo(out, 256 * 1024) }
        }
        values.clear()
        values.put(android.provider.MediaStore.Downloads.IS_PENDING, 0)
        ctx.contentResolver.update(uri, values, null, null)
        java.io.File(path).delete()
        uri.toString()
      } catch (e: Exception) {
        ""
      }
    }

    /** Called from Rust: the phone's own name (Settings › About phone ›
     *  Device name), else its maker and model (user 00:16Z). */
    @JvmStatic
    fun deviceName(): String {
      val named = appContext?.let {
        try { android.provider.Settings.Global.getString(it.contentResolver, android.provider.Settings.Global.DEVICE_NAME) } catch (e: Exception) { null }
      }?.trim()
      if (!named.isNullOrEmpty()) return named
      val maker = Build.MANUFACTURER.replaceFirstChar { it.uppercase() }
      return if (Build.MODEL.startsWith(Build.MANUFACTURER, ignoreCase = true)) Build.MODEL else "$maker ${Build.MODEL}"
    }

    /** Called from Rust: the phone's maker as Android reports it ("samsung",
     *  "Google"), for help that only some phones need (user 2026-10-10
     *  12:01Z: Samsung hides notification categories). */
    @JvmStatic
    fun maker(): String = Build.MANUFACTURER ?: ""

    /** Called from Rust (Scan setup code): "1" when the package is
     *  installed. Visible only for packages named in the manifest's <queries>. */
    @JvmStatic
    fun isInstalled(pkg: String): String {
      val ctx = appContext ?: return ""
      return try {
        ctx.packageManager.getPackageInfo(pkg, 0)
        "1"
      } catch (e: Exception) {
        "0"
      }
    }

    /** Called from Rust (the hub notice, user 2026-10-10 06:44Z: Tailscale
     *  turned itself off): "1" while a VPN is up (Tailscale is one), "0" when
     *  none is, "" when that can't be told (no network at all). Any VPN
     *  network counts, not only the default one: Tailscale routes only its
     *  own addresses. */
    @JvmStatic
    @Suppress("DEPRECATION") // allNetworks: still the way to list them all
    fun vpnActive(): String {
      val ctx = appContext ?: return ""
      return try {
        val cm = ctx.getSystemService(ConnectivityManager::class.java) ?: return ""
        val vpn = cm.allNetworks.any { cm.getNetworkCapabilities(it)?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) == true }
        if (vpn) "1" else if (cm.activeNetwork == null) "" else "0"
      } catch (e: Exception) {
        ""
      }
    }

    /** Called from Rust (Scan setup code): open Tailscale's store page, the
     *  Tailscale app, or the Wi-Fi settings; (Settings › Notifications) the
     *  Background connection category's settings. "1" when something opened. */
    @JvmStatic
    fun openApp(what: String): String {
      val ctx = appContext ?: return ""
      val ts = "com.tailscale.ipn"
      val tries = when (what) {
        "get_tailscale" -> listOf(
          Intent(Intent.ACTION_VIEW, Uri.parse("market://details?id=$ts")),
          Intent(Intent.ACTION_VIEW, Uri.parse("https://play.google.com/store/apps/details?id=$ts")),
        )
        "open_tailscale" -> listOfNotNull(ctx.packageManager.getLaunchIntentForPackage(ts))
        "wifi_settings" -> listOf(Intent(android.provider.Settings.ACTION_WIFI_SETTINGS))
        "app_settings" -> listOf(
          Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + ctx.packageName)),
        )
        // the Background connection category itself, else Hubchat's
        // notification page, else its app page (no categories before 8.0)
        "connection_notification" -> listOf(
          Intent(android.provider.Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
            .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, ctx.packageName)
            .putExtra(android.provider.Settings.EXTRA_CHANNEL_ID, CHANNEL_CONNECTION),
          Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS)
            .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, ctx.packageName),
          Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + ctx.packageName)),
        )
        else -> emptyList()
      }
      for (i in tries) {
        try {
          ctx.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
          return "1"
        } catch (e: Exception) {
          // no app takes it: try the next
        }
      }
      return "0"
    }

    /** Called from Rust: the display name of a content:// URI, or "". */
    @JvmStatic
    fun displayName(uri: String): String {
      val ctx = appContext ?: return ""
      return try {
        ctx.contentResolver.query(Uri.parse(uri), arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
          if (it.moveToFirst()) it.getString(0) ?: "" else ""
        } ?: ""
      } catch (e: Exception) {
        ""
      }
    }

    // ------------------------------------------------- in-app updates
    // (user 2026-10-09 08:29Z). Rust downloads the APK and checks its
    // signature; these hand it to Android's installer.

    /** Called from Rust: may Hubchat install its own updates ("1" or "0")? */
    @JvmStatic
    fun canInstallUpdates(): String {
      val ctx = appContext ?: return "0"
      return if (Build.VERSION.SDK_INT < 26 || ctx.packageManager.canRequestPackageInstalls()) "1" else "0"
    }

    /** Called from Rust: Settings › Install unknown apps, for Hubchat. */
    @JvmStatic
    fun openInstallSettings() {
      val ctx = appContext ?: return
      if (Build.VERSION.SDK_INT < 26) return
      val i = Intent(android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + ctx.packageName))
      ctx.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    /** The installer's last word (InstallReceiver): "", "confirm", "done" or "failed: …". */
    @Volatile var lastInstall: String = ""

    /** Android's confirmation for an update, kept while Hubchat is in the
     *  background (InstallReceiver); MainActivity opens it on return. */
    @Volatile var pendingConfirm: Intent? = null

    @JvmStatic
    fun installState(): String = lastInstall

    /** Called from Rust: test builds (package *.test) may read a local update feed. */
    @JvmStatic
    fun isTestBuild(): String = if (appContext?.packageName?.endsWith(".test") == true) "1" else "0"

    /**
     * Called from Rust with a downloaded, verified APK: install it over this
     * app with a PackageInstaller session. On Android 12+ it asks for no tap
     * when Android allows that (after the first in-app update); otherwise
     * InstallReceiver opens Android's confirmation. Returns "" or why it
     * couldn't start.
     */
    @JvmStatic
    fun installUpdate(path: String): String {
      val ctx = appContext ?: return "Hubchat isn't ready yet"
      return try {
        val installer = ctx.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(ctx.packageName)
        if (Build.VERSION.SDK_INT >= 31) params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        val id = installer.createSession(params)
        installer.openSession(id).use { session ->
          java.io.File(path).inputStream().use { input ->
            session.openWrite("hubchat.apk", 0, -1).use { out ->
              input.copyTo(out, 256 * 1024)
              session.fsync(out)
            }
          }
          lastInstall = ""
          pendingConfirm = null
          val flags = PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
          val status = PendingIntent.getBroadcast(ctx, id, Intent(ctx, InstallReceiver::class.java), flags)
          session.commit(status.intentSender)
        }
        ""
      } catch (e: Exception) {
        e.message ?: e.toString()
      }
    }

    /** Called from Rust to update the ongoing notification's text. */
    @JvmStatic
    fun setStatus(text: String) {
      lastStatus = text
      if (!running) return // no service, no ongoing notification
      val ctx = appContext ?: return
      ctx.getSystemService(NotificationManager::class.java).notify(ONGOING_ID, ongoing(ctx, text))
    }

    /** App start and a change of mode: the service (stay connected), or
     *  the core without it and the periodic check. */
    fun start(ctx: Context) {
      val i = Intent(ctx, ConnectionService::class.java)
      if (PushController.active(ctx)) {
        // A pending startForegroundService must reach onCreate and promote
        // itself before it can stop. onCreate rechecks the latest mode.
        if (running) ctx.stopService(i)
        attach(ctx)
        // The periodic check stays as a backup (user 2026-10-10 17:42Z): if
        // the push app stops delivering, messages come about 15 minutes late
        // instead of only when Hubchat is opened.
        schedule(ctx)
      } else if (stayConnected(ctx)) {
        startOrKeepChecks(
          start = { if (Build.VERSION.SDK_INT >= 26) ctx.startForegroundService(i) else ctx.startService(i) },
          cancelChecks = { WorkManager.getInstance(ctx).cancelUniqueWork(WORK) },
          // A distributor can disappear while Android forbids starting a
          // foreground service. Keep checks scheduled until the app opens.
          keepChecks = { attach(ctx); schedule(ctx) },
        )
      } else {
        // A pending startForegroundService must reach onCreate and promote
        // itself before it can stop. onCreate rechecks the latest mode.
        if (running) ctx.stopService(i)
        attach(ctx)
        schedule(ctx)
      }
    }

    private fun ongoing(ctx: Context, text: String): Notification {
      val open = PendingIntent.getActivity(
        ctx, 0, Intent(ctx, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
      return NotificationCompat.Builder(ctx, CHANNEL_CONNECTION)
        .setSmallIcon(R.drawable.ic_stat_hubchat)
        .setContentTitle("Hubchat")
        .setContentText(text)
        .setOngoing(true)
        .setSilent(true)
        .setPriority(NotificationCompat.PRIORITY_MIN)
        .setContentIntent(open)
        .build()
    }

    private fun channels(ctx: Context) {
      if (Build.VERSION.SDK_INT < 26) return
      val nm = ctx.getSystemService(NotificationManager::class.java)
      nm.createNotificationChannel(NotificationChannel(
        CHANNEL_CONNECTION, "Background connection", NotificationManager.IMPORTANCE_MIN).apply {
        description = "Keeps Hubchat connected to your hubs so messages arrive right away"
        setShowBadge(false)
      })
      nm.createNotificationChannel(NotificationChannel(
        CHANNEL_MESSAGES, "Messages", NotificationManager.IMPORTANCE_HIGH))
      // Android refuses while a foreground service still posts there, which
      // only the old version did; the next start tries again.
      try { nm.deleteNotificationChannel(CHANNEL_CONNECTION_OLD) } catch (e: SecurityException) {}
    }
  }

  override fun onCreate() {
    super.onCreate()
    appContext = applicationContext
    channels(this)
    val type = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_REMOTE_MESSAGING else 0
    ServiceCompat.startForeground(this, ONGOING_ID, ongoing(this, lastStatus ?: "Connecting…"), type)
    running = true
    TransferService.coverageChanged(this)
    startCore(filesDir.absolutePath)
    NotificationReplies.recover(this)
    stopIfUnneeded()
  }

  private fun stopIfUnneeded(): Boolean {
    if (!PushController.active(this) && stayConnected(this)) return false
    // onCreate has fulfilled Android's foreground-service contract first.
    stopForeground(STOP_FOREGROUND_REMOVE)
    stopSelf()
    return true
  }

  override fun onDestroy() {
    running = false
    TransferService.coverageChanged(this)
    super.onDestroy()
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int =
    if (stopIfUnneeded()) START_NOT_STICKY else START_STICKY

  override fun onBind(intent: Intent?): IBinder? = null
}

/**
 * Stay connected: the service replaces the periodic check, but only once
 * Android has taken it. While Hubchat is hidden, Android 12 and later refuse
 * a foreground service (IllegalStateException), and a missing permission is
 * a SecurityException; then the check stays as it is. Before, the check was
 * cancelled first and scheduled anew, which stopped the very check that
 * found a removed push app and ran another at once (push recheck, 2026-10-10).
 * Outside the class, so a JVM test runs it without the native library.
 */
internal fun startOrKeepChecks(start: () -> Unit, cancelChecks: () -> Unit, keepChecks: () -> Unit) {
  try {
    start()
  } catch (e: IllegalStateException) {
    keepChecks()
    return
  } catch (e: SecurityException) {
    keepChecks()
    return
  }
  cancelChecks()
}
