package dev.orgtree.hubchat

import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.Bitmap
import android.graphics.drawable.Icon
import android.os.Build
import android.os.PersistableBundle
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import androidx.core.graphics.drawable.IconCompat
import org.json.JSONObject

/**
 * Who a message notification is from, as the chat list shows them (docs/notification-pictures.md). From Android 11 on it
 * is a conversation: their picture stands where the app's icon would, which stays as a small badge. That needs a
 * long-lived shortcut for the chat; without one (older Android, or the system refused it) the picture is the
 * notification's large icon.
 */
internal object NoticeConversation {
  private const val LOOK = "look"
  private const val STATUS = "hubchat_reply_status"

  fun apply(ctx: Context, builder: NotificationCompat.Builder, title: String, body: String, open: Intent, json: String) {
    try {
      if (json.isEmpty()) return
      val data = JSONObject(json)
      val chat = contact(data)
      val label = data.optString("label").ifBlank { title }
      val picture = LauncherAvatar.bitmap(ctx, chat)
      // a feed's post is one of a group's messages: the feed, and who wrote it
      val by = if (data.isNull("sender")) null else contact(data.getJSONObject("sender"))
      val from = person(if (by != null) by.name else label, (by ?: chat).peer, if (by != null) LauncherAvatar.bitmap(ctx, by) else picture)
      val style = NotificationCompat.MessagingStyle(Person.Builder().setName("You").build())
        .addMessage(body, System.currentTimeMillis(), from)
      if (by != null) style.setConversationTitle(label).setGroupConversation(true)
      builder.setLargeIcon(picture).setStyle(style)
      shortcut(ctx, data.getString("me"), chat, label, picture, open)?.let { builder.setShortcutId(it) }
    } catch (_: Exception) {
      // a notification without its picture is still the notification
    }
  }

  /** A conversation has no place for a sub text: what became of a reply is its last message, from "You". */
  fun status(builder: NotificationCompat.Builder, shown: android.app.Notification, reply: String?, text: String) {
    val old = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(shown) ?: return
    val style = NotificationCompat.MessagingStyle(old.user).setConversationTitle(old.conversationTitle).setGroupConversation(old.isGroupConversation)
    old.messages.filterNot { it.extras.getBoolean(STATUS) }.forEach { style.addMessage(it) }
    val said = NotificationCompat.MessagingStyle.Message(if (reply.isNullOrBlank()) text else "$reply\n$text", System.currentTimeMillis(), null as Person?)
    said.extras.putBoolean(STATUS, true)
    builder.setStyle(style.addMessage(said))
  }

  private fun contact(o: JSONObject) = LauncherContact(o.getString("peer"), o.getString("name").replace("\u0000", "").ifBlank { o.getString("peer") },
    o.optString("kind", "person"), if (o.isNull("png")) null else o.optString("png").takeIf { it.isNotBlank() })

  private fun person(name: String, key: String, picture: Bitmap) =
    Person.Builder().setName(name).setKey(key).setIcon(IconCompat.createWithBitmap(picture)).build()

  /** The chat's shortcut, for the system only: LauncherShortcuts decides which ones the launcher lists. */
  private fun shortcut(ctx: Context, me: String, chat: LauncherContact, label: String, picture: Bitmap, open: Intent): String? {
    if (Build.VERSION.SDK_INT < 30 || me.isEmpty()) return null
    val manager = ctx.getSystemService(ShortcutManager::class.java) ?: return null
    val id = shortcutId(me, chat.peer)
    // the system counts changes made in the background: one that is right already is left alone
    val look = look(ctx, label, chat)
    fun held() = manager.getShortcuts(ShortcutManager.FLAG_MATCH_DYNAMIC or ShortcutManager.FLAG_MATCH_CACHED or ShortcutManager.FLAG_MATCH_PINNED)
      .firstOrNull { it.id == id && it.isEnabled && it.extras?.getString(LOOK) != null }
    val had = held()
    if (had?.extras?.getString(LOOK) != look) {
      manager.pushDynamicShortcut(longLived(ShortcutInfo.Builder(ctx, id), label, look)
        .setIcon(Icon.createWithBitmap(picture)).setRank(3)
        .setIntent(Intent(open).setAction(Intent.ACTION_VIEW)).build())
    }
    return held()?.id
  }

  /** The launcher's row and the notification's shortcut for one chat are one shortcut. */
  fun shortcutId(me: String, peer: String) = if (peer.startsWith("#")) "feed:$me:$peer" else "dm:$me:$peer"

  fun look(ctx: Context, label: String, chat: LauncherContact): String {
    val night = ctx.getSharedPreferences("launcher-avatar", Context.MODE_PRIVATE).getBoolean("dark", true)
    val of = listOf(label, chat.name, chat.kind, night.toString(), chat.png ?: "").joinToString("\u0000")
    return java.security.MessageDigest.getInstance("SHA-256").digest(of.toByteArray()).joinToString("") { "%02x".format(it) }
  }

  fun longLived(b: ShortcutInfo.Builder, label: String, look: String): ShortcutInfo.Builder {
    b.setShortLabel(label).setLongLabel(label)
    if (Build.VERSION.SDK_INT >= 29) b.setLongLived(true).setPerson(android.app.Person.Builder().setName(label).build())
    return b.setExtras(PersistableBundle().apply { putString(LOOK, look) })
  }
}
