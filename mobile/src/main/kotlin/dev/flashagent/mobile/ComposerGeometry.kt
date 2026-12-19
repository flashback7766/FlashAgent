package dev.flashagent.mobile

import android.os.Build
import android.view.RoundedCorner
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.tappableElement
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.lerp

internal data class ComposerGeometry(val side: Dp, val bottom: Dp, val radius: Dp)

// Keep the system gesture/navigation bar fully visible underneath the composer
// with a clean gap above it. IME padding is already applied by the screen container.
internal fun composerBounds(
    screenRadius: Dp,
    navigation: Dp,
    reserved: Dp,
    keyboard: Dp,
): ComposerGeometry {
    val navBottom = maxOf(navigation, reserved)
    val side = 12.dp
    val bottom = if (navBottom > 0.dp) navBottom + 8.dp else 12.dp
    val radius = 22.dp
    val lift = (keyboard / 96.dp).coerceIn(0f, 1f)
    return ComposerGeometry(
        lerp(side, 10.dp, lift),
        maxOf(lerp(bottom, 9.dp, lift), reserved - keyboard),
        lerp(radius, 21.dp, lift),
    )
}

@Composable
internal fun composerGeometry(): ComposerGeometry {
    val density = LocalDensity.current
    val view = LocalView.current
    // A rotation or display-size change can change the radii, even at the same density.
    val config = LocalConfiguration.current
    val radiusPx =
        if (Build.VERSION.SDK_INT >= 31 && config.screenHeightDp > config.screenWidthDp) {
            val insets = view.rootWindowInsets
            minOf(
                insets?.getRoundedCorner(RoundedCorner.POSITION_BOTTOM_LEFT)?.radius ?: 0,
                insets?.getRoundedCorner(RoundedCorner.POSITION_BOTTOM_RIGHT)?.radius ?: 0,
            )
        } else 0
    return with(density) {
        composerBounds(
            radiusPx.toDp(),
            WindowInsets.navigationBars.getBottom(this).toDp(),
            maxOf(
                    WindowInsets.tappableElement.getBottom(this),
                    WindowInsets.displayCutout.getBottom(this),
                )
                .toDp(),
            WindowInsets.ime.getBottom(this).toDp(),
        )
    }
}
