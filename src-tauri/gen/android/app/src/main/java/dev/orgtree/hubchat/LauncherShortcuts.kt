package dev.orgtree.hubchat

import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.net.Uri
import android.os.Build
import org.json.JSONArray

object LauncherShortcuts {
  // one at a time with a notification, which may add its chat's shortcut (NoticeConversation)
  fun update(context: Context, owner: String, json: String): String = synchronized(NotificationReplies) { publish(context, owner, json) }

  /** What the launcher lists, once it was told. Null: not since the app started. */
  private var listed: Set<String>? = null

  private fun isChat(id: String) = id.startsWith("dm:") || id.startsWith("feed:")

  /** A notification's shortcut (NoticeConversation) shows in the launcher's list until this. The system keeps its own
   *  copy of one a notification has used; only from then on may it go from the list. */
  fun tidy(context: Context) = synchronized(NotificationReplies) {
    val rows = listed
    if (Build.VERSION.SDK_INT < 30 || rows == null) return
    try {
      val manager = context.getSystemService(ShortcutManager::class.java) ?: return
      val cached = manager.getShortcuts(ShortcutManager.FLAG_MATCH_CACHED).map { it.id }.toSet()
      val extra = manager.dynamicShortcuts.map { it.id }.filter { isChat(it) && it !in rows && it in cached }
      if (extra.isNotEmpty()) manager.removeDynamicShortcuts(extra)
    } catch (_: Exception) {
    }
  }

  private fun publish(context: Context, owner: String, json: String): String {
    if (Build.VERSION.SDK_INT < 25) return ""
    val manager = context.getSystemService(ShortcutManager::class.java) ?: return "Launcher unavailable"
    return try {
      val data = JSONArray(json)
      // a feed row's launch link (K20, K53): the feed link with the owner, from the Rust projection
      val links = (0 until data.length()).associate { i ->
        val row = data.getJSONObject(i)
        row.getString("peer") to (if (row.isNull("link")) null else row.optString("link").takeIf { it.startsWith("hubchat://feed") })
      }
      val rows = launcherContacts((0 until data.length()).map { i ->
        val row = data.getJSONObject(i)
        LauncherContact(row.getString("peer"), row.getString("name"), row.optString("kind", "person"),
          if (row.isNull("png")) null else row.optString("png").takeIf { it.isNotBlank() })
      }).take(4)
      val shortcuts = if (owner.isEmpty()) emptyList() else rows.mapIndexed { rank, row ->
        val feedLink = links[row.peer]
        val uri = if (feedLink != null) Uri.parse(feedLink) else Uri.Builder().scheme("hubchat").authority("chat")
          .appendQueryParameter("to", row.peer).appendQueryParameter("owner", owner).build()
        NoticeConversation.longLived(ShortcutInfo.Builder(context, NoticeConversation.shortcutId(owner, row.peer)), row.name,
          NoticeConversation.look(context, row.name, row))
          .setRank(rank)
          .setIcon(LauncherAvatar.icon(context, row))
          .setIntent(Intent(context, MainActivity::class.java).setAction(Intent.ACTION_VIEW)
            .setData(uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP))
          .build()
      }
      // No pinned shortcut is requested. Disable stale pinned copies a user may
      // have dragged out, and also bind every intent to its originating identity.
      val ids = shortcuts.map { it.id }.toSet()
      val prefix = "dm:$owner:"
      val feedPrefix = "feed:$owner:"
      val ours = { id: String -> id.startsWith(prefix) || id.startsWith(feedPrefix) }
      val stale = manager.pinnedShortcuts.filter { isChat(it.id) && (owner.isEmpty() || !ours(it.id)) }.map { it.id }
      if (stale.isNotEmpty()) manager.disableShortcuts(stale)
      // Clearing another identity's names must not depend on the update quota.
      if (owner.isEmpty() || manager.dynamicShortcuts.any { !ours(it.id) }) manager.removeAllDynamicShortcuts()
      // and the names and pictures the system keeps of chats that had a notification
      if (Build.VERSION.SDK_INT >= 30) {
        val kept = manager.getShortcuts(ShortcutManager.FLAG_MATCH_CACHED or ShortcutManager.FLAG_MATCH_PINNED).map { it.id }.filter { isChat(it) && (owner.isEmpty() || !ours(it)) }
        if (kept.isNotEmpty()) manager.removeLongLivedShortcuts(kept)
      }
      if (!manager.setDynamicShortcuts(shortcuts)) return "Launcher update deferred"
      listed = ids
      if (ids.isNotEmpty()) manager.enableShortcuts(ids.toList())
      ""
    } catch (_: Exception) {
      // A launcher/API failure must never break message sync or disclose contact data.
      "Launcher update failed"
    }
  }
}
