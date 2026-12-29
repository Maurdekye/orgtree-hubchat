package dev.orgtree.hubchat

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.Typeface
import android.graphics.drawable.Icon
import android.util.Base64
import androidx.core.graphics.PathParser

/** Contact shortcut bitmap; no activity, network, disk cache or generic app icon. */
internal object LauncherAvatar {
  fun icon(context: Context, contact: LauncherContact): Icon =
    // A transparent bitmap is supported on API25, unlike adaptive
    // bitmaps (API26+), and avoids launcher masks cutting off the initials.
    Icon.createWithBitmap(bitmap(context, contact))

  /** The chat list's avatar: the picture, else an agent's terminal, else initials, in its kind's shape and colours. */
  fun bitmap(context: Context, contact: LauncherContact): Bitmap {
    val night = context.getSharedPreferences("launcher-avatar", Context.MODE_PRIVATE).getBoolean("dark", true)
    val bitmap = Bitmap.createBitmap(128, 128, Bitmap.Config.ARGB_8888)
    val canvas = Canvas(bitmap)
    val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    // a feed's row (Mail hub feeds): the list's flat hexagon, lib/hexagon.ts via the generated recipe
    val isFeed = contact.kind == "feed"
    val bounds = RectF(0f, 0f, 128f, 128f)
    val radius = 128f * LauncherAvatarRecipe.corner(contact.kind)
    val hex = Path().apply {
      val k = 128f / 100f
      val at = LauncherAvatarRecipe.hexPoints
      moveTo(at[0] * k, at[1] * k)
      for (i in 2 until at.size step 2) lineTo(at[i] * k, at[i + 1] * k)
      close()
    }
    fun drawShape(p: Paint) {
      if (isFeed) {
        // filled AND stroked with round joins, as the client's SVG mask: the stroke rounds the corners
        val style = p.style
        p.style = Paint.Style.FILL_AND_STROKE
        p.strokeWidth = LauncherAvatarRecipe.hexStroke * 128f / 100f
        p.strokeJoin = Paint.Join.ROUND
        canvas.drawPath(hex, p)
        p.style = style
      }
      else canvas.drawRoundRect(bounds, radius, radius, p)
    }
    val profile = decode(contact.png)
    if (profile != null) {
      // The transparent photo sits over the same avatar tint and app surface
      // as the contact list, rather than the launcher's chosen panel colour.
      paint.color = LauncherAvatarRecipe.profileBackground(contact.kind, night)
      drawShape(paint)
      val shader = BitmapShader(profile, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP)
      val matrix = Matrix()
      matrix.setScale(128f / profile.width, 128f / profile.height)
      shader.setLocalMatrix(matrix)
      paint.shader = shader
      drawShape(paint)
      paint.shader = null
      profile.recycle()
    } else {
      val colors = LauncherAvatarRecipe.initialsColors(contact.kind, night)
      paint.color = colors.background
      drawShape(paint)
      paint.color = colors.foreground
      if (contact.kind == "agent") {
        PathParser.createPathFromPathData(LauncherAvatarRecipe.terminal)?.let {
          // 55% of the avatar, as `.av .ic`
          val side = 128f * 0.55f
          it.transform(Matrix().apply { setScale(side / 24f, side / 24f); postTranslate((128f - side) / 2f, (128f - side) / 2f) })
          canvas.drawPath(it, paint)
        }
        return bitmap
      }
      paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
      paint.textSize = 128f * 16f / 44f
      paint.textAlign = Paint.Align.CENTER
      val text = LauncherAvatarRecipe.initials(contact.name)
      if (paint.measureText(text) > 116f) paint.textSize *= 116f / paint.measureText(text)
      canvas.drawText(text, 64f, 64f - (paint.ascent() + paint.descent()) / 2f, paint)
    }
    return bitmap
  }

  private fun decode(data: String?): Bitmap? = try {
    if (data == null || data.length > 350000) null else {
      val bytes = Base64.decode(data, Base64.NO_WRAP)
      val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
      BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
      if (bounds.outWidth !in 1..512 || bounds.outHeight != bounds.outWidth || bounds.outMimeType != "image/png") null
      else BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
    }
  } catch (_: Exception) { null } // corrupted/unavailable bytes get real initials
}
