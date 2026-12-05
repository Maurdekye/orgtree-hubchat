package dev.orgtree.hubchat

fun main() {
  val rows = (1..8).map { LauncherContact("peer$it.123456", "Contact $it") }
  check(launcherContacts(rows) == rows.take(4))
  check(launcherContacts(emptyList()).isEmpty())
  check(launcherContacts(listOf(rows[0], rows[0]) + rows.drop(1)) == rows.take(4))
  val clean = launcherContacts(listOf(LauncherContact("", "skip"), LauncherContact("p.123456", "\u0000")))
  check(clean == listOf(LauncherContact("p.123456", "p.123456")))
  check(launcherContacts(rows.reversed()).map {it.peer} == rows.reversed().take(4).map {it.peer})
  val pictured = LauncherContact("p.123456", "Person", "org", "normalized-png")
  check(launcherContacts(listOf(pictured)).single() == pictured)
  for (night in listOf(true, false)) {
    check(LauncherAvatarRecipe.colors("org", night) != LauncherAvatarRecipe.colors("person", night))
    check(LauncherAvatarRecipe.colors("agent", night) != LauncherAvatarRecipe.colors("person", night))
    check(LauncherAvatarRecipe.colors("agent", night) == LauncherAvatarRecipe.colors("chat", night))
    check(LauncherAvatarRecipe.colors("custom", night) != LauncherAvatarRecipe.colors("org", night))
    check(LauncherAvatarRecipe.colors("custom", night) != LauncherAvatarRecipe.colors("agent", night))
    check(LauncherAvatarRecipe.colors("unknown", night) == LauncherAvatarRecipe.colors("person", night))
  }
  check(LauncherAvatarRecipe.colors("person", true) != LauncherAvatarRecipe.colors("person", false))
  val surface = 0xff28323c.toInt()
  check(LauncherAvatarRecipe.over(0x00c80000, surface) == surface)
  check(LauncherAvatarRecipe.over(0x80c80000.toInt(), surface) == 0xff78191e.toInt())
  check(LauncherAvatarRecipe.over(0xffc80000.toInt(), surface) == 0xffc80000.toInt())
  for (night in listOf(true, false)) for (kind in listOf("person", "org", "agent", "custom")) {
    check(LauncherAvatarRecipe.profileBackground(kind, night) ushr 24 == 255)
    val initials = LauncherAvatarRecipe.initialsColors(kind, night)
    check(initials.background == LauncherAvatarRecipe.profileBackground(kind, night))
    check(initials.background ushr 24 == 255)
    check(initials.foreground == LauncherAvatarRecipe.colors(kind, night).foreground)
  }
  checkLauncherAvatarParity()
  println("PASS launcher policy11/11: last4, empty, dedupe, labels, order, avatar payload, kind/theme palette, profile alpha composition, opaque background, initials/profile matte match")
}
