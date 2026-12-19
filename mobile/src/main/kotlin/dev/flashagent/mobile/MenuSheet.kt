package dev.flashagent.mobile

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.*
import kotlinx.coroutines.CancellationException
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.*
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

internal fun shouldDismissMenu(hidden: Float, velocityDp: Float): Boolean =
    velocityDp > 750f || (velocityDp > -750f && hidden >= .28f)

// Only one animation owns the sheet. Scroll hands the gesture to the sheet when
// the user pulls past the start of the list, and takes it back at full expansion.
private class SheetMotion(val scope: CoroutineScope, val density: Float, val dismiss: () -> Unit) :
    NestedScrollConnection {
    var hidden by mutableFloatStateOf(1f)
        private set

    var height = 0
    private var closing = false
    private var sliding = false
    private var animation: Job? = null

    fun settle(close: Boolean = false, fling: Boolean = false) {
        if (closing) return
        closing = close
        sliding = false
        animation?.cancel()
        animation =
            scope.launch {
                val spec =
                    if (fling)
                        tween<Float>(
                            (220 * (1f - hidden)).toInt().coerceAtLeast(65),
                            easing = LinearOutSlowInEasing,
                        )
                    else if (close)
                        tween<Float>(175, easing = CubicBezierEasing(.4f, 0f, 1f, 1f))
                    else tween<Float>(225, easing = CubicBezierEasing(.16f, 1f, .3f, 1f))
                animate(hidden, if (close) 1f else 0f, animationSpec = spec) { value, _ ->
                    hidden = value
                }
                if (close) dismiss()
            }
    }

    fun drag(delta: Float): Float {
        if (closing || height <= 0 || delta == 0f) return 0f
        animation?.cancel()
        sliding = true
        val before = hidden
        hidden = (before + delta / height).coerceIn(0f, 1f)
        return (hidden - before) * height
    }

    fun previewBack(progress: Float) {
        if (closing) return
        animation?.cancel()
        sliding = true
        hidden = progress.coerceIn(0f, 1f) * 0.48f
    }

    fun cancelBack() {
        sliding = false
        settle(close = false)
    }

    fun release(velocity: Float) {
        if (sliding)
            settle(shouldDismissMenu(hidden, velocity / density), fling = velocity / density > 750f)
    }

    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset =
        if (source == NestedScrollSource.UserInput && available.y < 0 && hidden > 0)
            Offset(0f, drag(available.y))
        else Offset.Zero

    override fun onPostScroll(
        consumed: Offset,
        available: Offset,
        source: NestedScrollSource,
    ): Offset =
        if (source == NestedScrollSource.UserInput && available.y > 0) Offset(0f, drag(available.y))
        else Offset.Zero

    override suspend fun onPreFling(available: Velocity): Velocity {
        val take = sliding && hidden > 0
        release(available.y)
        return if (take) Velocity(0f, available.y) else Velocity.Zero
    }
}

// Remain in the activity window so opening a picker never renegotiates system bars.
// Use the measured height only for translation, never to compute layout or insets.
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun MenuSheet(
    title: String,
    onDismiss: () -> Unit,
    content: @Composable (close: () -> Unit) -> Unit,
) {
    val en = LocalEnglish.current
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current.density
    val dismiss by rememberUpdatedState(onDismiss)
    val motion = remember(density) { SheetMotion(scope, density) { dismiss() } }
    val close = { motion.settle(close = true) }
    LaunchedEffect(motion) { motion.settle() }
    var backScale by remember { mutableFloatStateOf(1f) }
    PredictiveBackHandler(enabled = true) { progress ->
        try {
            progress.collect { backEvent ->
                val p = backEvent.progress.coerceIn(0f, 1f)
                motion.previewBack(p)
                backScale = 1f - p * 0.045f
            }
            backScale = 1f
            close()
        } catch (_: CancellationException) {
            backScale = 1f
            motion.cancelBack()
        }
    }
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.BottomCenter) {
        Box(
            Modifier.matchParentSize()
                .graphicsLayer { alpha = (1f - motion.hidden) * .34f }
                .background(Color.Black)
                .clickable(
                    interactionSource = null,
                    indication = null,
                    onClickLabel = tr(en, "Закрыть", "Close"),
                    onClick = close,
                )
        )
        Box(
            Modifier.windowInsetsPadding(
                WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)
            ).imePadding()
        ) {
            Surface(
                modifier =
                    Modifier.widthIn(max = 640.dp)
                        .fillMaxWidth()
                        .onSizeChanged { motion.height = it.height }
                        .graphicsLayer {
                            translationY = size.height * motion.hidden
                            scaleX = backScale
                            scaleY = backScale
                        }
                        .semantics {
                            paneTitle = title
                            dismiss {
                                close()
                                true
                            }
                        }
                        .nestedScroll(motion),
                color = panel,
                contentColor = ink,
                shape = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp),
            ) {
                Column(
                    Modifier.windowInsetsPadding(
                        WindowInsets.navigationBarsIgnoringVisibility.only(WindowInsetsSides.Bottom)
                    )
                ) {
                    Box(
                        Modifier.fillMaxWidth()
                            .height(34.dp)
                            .draggable(
                                rememberDraggableState { motion.drag(it) },
                                Orientation.Vertical,
                                onDragStopped = { motion.release(it) },
                            ),
                        contentAlignment = Alignment.Center,
                    ) {
                        Box(Modifier.size(34.dp, 3.5.dp).background(strongEdge, CircleShape))
                    }
                    content(close)
                }
            }
        }
    }
}
