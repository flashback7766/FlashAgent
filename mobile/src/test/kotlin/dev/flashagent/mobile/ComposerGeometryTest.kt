package dev.flashagent.mobile

import androidx.compose.ui.unit.dp
import org.junit.Assert.*
import org.junit.Test

class ComposerGeometryTest {
    @Test
    fun composerSitsCleanlyAboveVisibleGestureBar() {
        val bar = composerBounds(45.dp, 24.dp, 0.dp, 0.dp)
        assertEquals(12.dp, bar.side)
        assertEquals(32.dp, bar.bottom)
        assertTrue(bar.bottom >= 24.dp + 8.dp)
    }

    @Test
    fun zeroInsetUsesCompactBottomGap() {
        val bar = composerBounds(45.dp, 0.dp, 0.dp, 0.dp)
        assertEquals(12.dp, bar.side)
        assertEquals(12.dp, bar.bottom)
    }

    @Test
    fun raisedComposerFollowsKeyboardEvenWhenFocusRemains() {
        val dock = composerBounds(45.dp, 24.dp, 0.dp, 0.dp)
        val midway = composerBounds(45.dp, 24.dp, 0.dp, 48.dp)
        val raised = composerBounds(45.dp, 24.dp, 0.dp, 290.dp)
        assertTrue(dock.bottom > midway.bottom && midway.bottom > raised.bottom)
        assertEquals(21.dp, raised.radius)
        assertEquals(9.dp, raised.bottom)
    }

    @Test
    fun reserveButtonNavigationAndFallbackForSquareScreens() {
        val buttons = composerBounds(45.dp, 48.dp, 48.dp, 0.dp)
        assertTrue(buttons.bottom >= 56.dp)
        val square = composerBounds(0.dp, 24.dp, 0.dp, 0.dp)
        assertEquals(22.dp, square.radius)
        assertEquals(32.dp, square.bottom)
    }
}
