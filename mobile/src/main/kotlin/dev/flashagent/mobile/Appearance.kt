package dev.flashagent.mobile

import android.os.Build
import android.view.Window
import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

enum class ThemeMode(val title: String) {
    System("Система"),
    Light("Светлая"),
    Dark("Тёмная"),
}

val spriteTint
    @Composable get() = LocalSpriteTint.current
private val LocalSpriteTint = compositionLocalOf { Color(0xff6b93e0) }
val lightMode
    @Composable get() = MaterialTheme.colorScheme.background.red > .5f
val ink
    @Composable get() = MaterialTheme.colorScheme.onSurface
val muted
    @Composable get() = MaterialTheme.colorScheme.onSurfaceVariant
val panel
    @Composable get() = MaterialTheme.colorScheme.surface
val elevated
    @Composable get() = MaterialTheme.colorScheme.surfaceVariant
val edge
    @Composable get() = MaterialTheme.colorScheme.outlineVariant
val strongEdge
    @Composable get() = MaterialTheme.colorScheme.outline
val mint
    @Composable get() = MaterialTheme.colorScheme.tertiary
val lilac
    @Composable get() = MaterialTheme.colorScheme.secondary
val accent
    @Composable get() = MaterialTheme.colorScheme.primary
val warn
    @Composable get() = if (lightMode) Color(0xffb4690e) else Color(0xfff5b942)

// Disciplined accents: Neutral Graphite/White (default flagship), Slate Blue, Soft Indigo, Calm Sage
val accents = listOf(Color(0xffe8e8ee), Color(0xff6b93e0), Color(0xff9b87e6), Color(0xff4db38b))
val dayAccents = listOf(Color(0xff1c1c21), Color(0xff2557c7), Color(0xff6d4fd6), Color(0xff147a55))
private val mascotAccents = listOf(Color(0xff6b93e0), Color(0xff6b93e0), Color(0xff9b87e6), Color(0xff4db38b))

@Composable
fun Appearance(vm: Demo, window: Window, content: @Composable () -> Unit) {
    val light =
        when (vm.theme) {
            ThemeMode.System -> !isSystemInDarkTheme()
            ThemeMode.Light -> true
            ThemeMode.Dark -> false
        }
    val safeAccent = vm.accent.coerceIn(0, accents.lastIndex)
    val tint by
        animateColorAsState((if (light) dayAccents else accents)[safeAccent], label = "Accent")
    val scheme =
        if (light)
            lightColorScheme(
                primary = tint,
                onPrimary = Color.White,
                secondary = Color(0xff6d4fd6),
                tertiary = Color(0xff157f59),
                error = Color(0xffcf2e2e),
                background = Color(0xfff9f9fb),
                onBackground = Color(0xff131316),
                surface = Color.White,
                onSurface = Color(0xff131316),
                surfaceVariant = Color(0xfff0f0f4),
                onSurfaceVariant = Color(0xff666672),
                outlineVariant = Color(0xffe6e6ed),
                outline = Color(0xffccccd6),
                secondaryContainer = Color(0xffebeff8),
                onSecondaryContainer = Color(0xff1b3466),
            )
        else
            darkColorScheme(
                primary = tint,
                onPrimary = Color(0xff0b0b0e),
                secondary = Color(0xff9b87e6),
                tertiary = Color(0xff4db38b),
                error = Color(0xffe56b6b),
                background = if (vm.amoled) Color.Black else Color(0xff0b0b0d),
                onBackground = Color(0xfff4f4f6),
                surface = if (vm.amoled) Color(0xff0f0f12) else Color(0xff16161b),
                onSurface = Color(0xfff4f4f6),
                surfaceVariant = if (vm.amoled) Color(0xff18181d) else Color(0xff222228),
                onSurfaceVariant = Color(0xff8c8c98),
                outlineVariant = Color(0xff282830),
                outline = Color(0xff3e3e48),
                secondaryContainer = Color(0xff1f222c),
                onSecondaryContainer = Color(0xffdde4f2),
            )
    val sprite by animateColorAsState(mascotAccents[safeAccent], label = "Mascot tint")
    val english = resolveEnglish(vm.languageMode)
    CompositionLocalProvider(
        LocalSpriteTint provides sprite,
        LocalEnglish provides english,
    ) {
        MaterialTheme(colorScheme = scheme) {
            SystemBars(window, vm.hideHandle)
            content()
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SystemBars(window: Window, hideHandle: Boolean) {
    val view = LocalView.current
    val density = LocalDensity.current
    val light = lightMode
    val buttons = WindowInsets.tappableElementIgnoringVisibility
    val gestureNavigation =
        Build.VERSION.SDK_INT >= 29 &&
            buttons.getBottom(density) == 0 &&
            buttons.getLeft(density, androidx.compose.ui.unit.LayoutDirection.Ltr) == 0 &&
            buttons.getRight(density, androidx.compose.ui.unit.LayoutDirection.Ltr) == 0
    val keyboard = WindowInsets.isImeVisible
    val focused = androidx.compose.ui.platform.LocalWindowInfo.current.isWindowFocused
    LaunchedEffect(window, light, hideHandle, gestureNavigation, keyboard, focused) {
        if (!focused) return@LaunchedEffect
        val bars = WindowCompat.getInsetsController(window, view)
        bars.isAppearanceLightStatusBars = light
        bars.isAppearanceLightNavigationBars = light
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_DEFAULT
        bars.show(WindowInsetsCompat.Type.navigationBars())
    }
}
