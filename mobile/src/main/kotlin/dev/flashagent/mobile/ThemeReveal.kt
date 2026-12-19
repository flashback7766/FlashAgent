package dev.flashagent.mobile

import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ValueAnimator
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.view.View
import android.view.ViewGroup
import android.view.animation.PathInterpolator
import androidx.compose.ui.geometry.Offset
import kotlin.math.hypot
import kotlin.math.max

// Uncover the new palette from the selected control across the whole activity.
internal class ThemeReveal {
    private var animator: ValueAnimator? = null

    fun cancel() {
        animator?.cancel()
        animator = null
    }

    fun play(activity: View, origin: Offset, change: () -> Unit) {
        cancel()
        val root = activity.rootView as? ViewGroup
        if (
            root == null ||
                !root.isLaidOut ||
                !ValueAnimator.areAnimatorsEnabled() ||
                root.width <= 0 ||
                root.height <= 0
        ) {
            change()
            return
        }
        val location = IntArray(2)
        root.getLocationOnScreen(location)
        val center = origin - Offset(location[0].toFloat(), location[1].toFloat())
        val radius =
            hypot(max(center.x, root.width - center.x), max(center.y, root.height - center.y))
        // Bound memory use on tablets. Never persist or export the previous frame.
        val scale = minOf(1f, 1600f / max(root.width, root.height))
        val old =
            Bitmap.createBitmap(
                (root.width * scale).toInt().coerceAtLeast(1),
                (root.height * scale).toInt().coerceAtLeast(1),
                Bitmap.Config.ARGB_8888,
            )
        val canvas = Canvas(old)
        canvas.scale(scale, scale)
        root.draw(canvas)
        val overlay =
            object : View(root.context) {
                val brush = Paint(Paint.FILTER_BITMAP_FLAG)
                val circle = Path()
                val bounds = android.graphics.Rect(0, 0, root.width, root.height)
                var fraction = 0f

                override fun onDraw(canvas: Canvas) {
                    if (old.isRecycled) return
                    circle.rewind()
                    circle.addCircle(center.x, center.y, radius * fraction, Path.Direction.CW)
                    canvas.save()
                    canvas.clipOutPath(circle)
                    canvas.drawBitmap(old, null, bounds, brush)
                    canvas.restore()
                }
            }
        overlay.layout(0, 0, root.width, root.height)
        root.overlay.add(overlay)
        change()
        animator =
            ValueAnimator.ofFloat(0f, 1f).apply {
                duration = 590L
                interpolator = PathInterpolator(.28f, .04f, .18f, 1f)
                addUpdateListener {
                    overlay.fraction = it.animatedValue as Float
                    overlay.invalidate()
                }
                addListener(
                    object : AnimatorListenerAdapter() {
                        override fun onAnimationEnd(animation: Animator) {
                            root.overlay.remove(overlay)
                            if (!old.isRecycled) old.recycle()
                            if (animator === animation) animator = null
                        }
                    }
                )
                start()
            }
    }
}
