package dev.flashagent.mobile

import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.*
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.unit.*
import kotlin.math.*
import kotlin.math.PI
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

// Observe the press without consuming it, so scrolling and Material gestures still win.
fun Modifier.springPress(depth: Float = .955f): Modifier = composed {
    val scale = remember { Animatable(1f) }
    val scope = rememberCoroutineScope()
    var pressGen by remember { mutableIntStateOf(0) }
    graphicsLayer {
            scaleX = scale.value
            scaleY = scale.value
        }
        .pointerInput(depth) {
            awaitEachGesture {
                val down = awaitFirstDown(false, PointerEventPass.Initial)
                val gen = ++pressGen
                scope.launch { scale.animateTo(depth, tween(85)) }
                val up = waitForUpOrCancellation(PointerEventPass.Initial)
                scope.launch {
                    val held = (up?.uptimeMillis ?: down.uptimeMillis + 80) - down.uptimeMillis
                    if (held < 70) delay(70 - held)
                    if (pressGen == gen) scale.animateTo(1f, spring(.52f, 650f))
                }
            }
        }
}

@Composable
fun Swap(value: String, content: @Composable (String) -> Unit) {
    AnimatedContent(
        value,
        transitionSpec = {
            (fadeIn(tween(160)) + slideInVertically { it / 3 }) togetherWith
                (fadeOut(tween(105)) + slideOutVertically { -it / 3 })
        },
        label = "Selection",
        content = { content(it) },
    )
}

// The same sprite docks into the activity log. All continuous animation
// is read in the drawing/layer phase so typing does not redraw the whole page.
@Composable
fun Mascot(vm: Demo, small: Boolean = false, waiting: Boolean = false, onTap: () -> Unit = {}) {
    val en = LocalEnglish.current
    val active = vm.motion
    val clock =
        if (active)
            rememberInfiniteTransition(label = "Float")
                .animateFloat(
                    0f,
                    1f,
                    infiniteRepeatable(tween(if (small) 2400 else 5200, easing = LinearEasing)),
                    label = "Orbit",
                )
        else remember { mutableFloatStateOf(0f) }
    val jump = remember { Animatable(0f) }
    val arrival = remember { Animatable(if (active) 0f else 1f) }
    val pulse = remember { Animatable(0f) }
    val burst = remember { Animatable(1f) }
    var delta by remember { mutableStateOf(Offset.Zero) }
    val springBack = remember { Animatable(Offset.Zero, Offset.VectorConverter) }
    val radius = with(LocalDensity.current) { 96.dp.toPx() }
    val haptic = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    var taps by remember { mutableIntStateOf(0) }
    val typed = if (small) 0 else vm.chat.draft.length
    val gaze =
        animateFloatAsState(
            if (typed > 0 && active) ((typed % 26) - 13) / 13f else 0f,
            spring(.8f, 260f),
            label = "Read",
        )
    LaunchedEffect(typed) {
        if (typed > 0 && active) {
            pulse.snapTo(.7f)
            pulse.animateTo(0f, spring(.54f, 370f))
        } else pulse.snapTo(0f)
    }
    LaunchedEffect(active) {
        if (active)
            arrival.animateTo(1f, tween(if (small) 320 else 680, easing = LinearOutSlowInEasing))
        else arrival.snapTo(1f)
    }
    fun pop() {
        if (!active) return
        scope.launch {
            burst.snapTo(0f)
            burst.animateTo(1f, tween(730, easing = LinearOutSlowInEasing))
        }
    }
    LaunchedEffect(taps) {
        if (taps > 0 && active) {
            jump.animateTo(-.32f, tween(85))
            pop()
            jump.animateTo(1f, tween(180, easing = LinearOutSlowInEasing))
            jump.animateTo(0f, spring(.4f, 225f))
        }
    }
    val drag =
        if (small || !active) Modifier
        else
            Modifier.pointerInput(radius) {
                fun release() {
                    val from = delta
                    delta = Offset.Zero
                    pop()
                    if (vm.haptics) haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    scope.launch {
                        springBack.snapTo(from)
                        springBack.animateTo(Offset.Zero, spring(.36f, 190f))
                    }
                }
                detectDragGestures(onDragEnd = { release() }, onDragCancel = { release() }) {
                    change,
                    amount ->
                    change.consume()
                    val raw = delta + amount
                    delta = raw * (radius / max(radius, raw.getDistance()))
                }
            }
    val tint = spriteTint
    val sparkle = lilac
    Box(
        Modifier.size(if (small) 26.dp else 118.dp, if (small) 24.dp else 84.dp),
        contentAlignment = Alignment.Center,
    ) {
        if (!small)
            Canvas(Modifier.fillMaxSize()) {
                val t = clock.value * 2 * PI
                val origin = center + delta + springBack.value
                for (i in 0..5) {
                    val a = t + i * 1.05
                    val r = (if (i % 2 == 0) 42 else 54).dp.toPx()
                    val pt =
                        Offset(
                            origin.x + if (i % 2 == 0) -r else r,
                            origin.y + ((i / 2 - 1) * 15 + sin(a) * 4).toFloat().dp.toPx(),
                        )
                    val color =
                        (if (i % 3 == 1) sparkle else tint).copy(
                            alpha = (.36 + .26 * sin(2 * a)).toFloat() * arrival.value
                        )
                    val u = if (i == 1 || i == 4) 2.dp.toPx() else 1.7.dp.toPx()
                    if (i == 1 || i == 4) {
                        drawRect(color, pt - Offset(2 * u, 0f), Size(u * 5, u))
                        drawRect(color, pt - Offset(0f, 2 * u), Size(u, u * 5))
                    } else drawRect(color, pt, Size(u * 1.5f, u * 1.5f))
                }
                val f = burst.value
                if (f < 1f)
                    for (i in 0..21) {
                        val angle = i * 2.4
                        val r = (20 + f * (55 + (i % 5) * 11)).dp.toPx()
                        val v = Offset(cos(angle).toFloat(), sin(angle).toFloat())
                        val pt = center + v * r + Offset(0f, (f * f * 20 - 14).dp.toPx())
                        val s = (2 + i % 4).dp.toPx()
                        drawRect((if (i % 2 == 0) tint else sparkle).copy(1 - f), pt, Size(s, s))
                    }
            }
        val click =
            if (small) Modifier
            else
                Modifier.then(drag).clickable(
                    remember { MutableInteractionSource() },
                    null,
                    onClickLabel = tr(en, "Поприветствовать", "Greet mascot"),
                ) {
                    taps++
                    onTap()
                }
        Sprite(
            Modifier.width(if (small) 24.dp else 62.dp)
                .graphicsLayer {
                    val d = delta + springBack.value
                    val flight = sin(4 * PI * clock.value).toFloat()
                    val hop = jump.value
                    translationX = d.x
                    translationY =
                        d.y +
                            ((if (small) 1.5f else 4f) * flight - 23f * hop - 3f * pulse.value)
                                .dp
                                .toPx()
                    rotationZ =
                        d.x / radius * 19 +
                            hop * (if (taps % 2 == 0) 12f else -12f) +
                            gaze.value * 3
                    rotationY = d.x / radius * 28
                    rotationX = -d.y / radius * 22
                    scaleX = 1f - .12f * hop + .045f * pulse.value
                    scaleY = 1f + .15f * hop - .048f * pulse.value
                }
                .then(click),
            phase = clock,
            assembly = arrival,
            gaze = gaze,
            reading = typed > 0,
            waiting = waiting,
            happy = jump,
        )
    }
}

enum class MascotMood {
    Idle,
    Thinking,
    Executing,
    Approval,
    Warning,
    Error,
    Done,
}

@Composable
internal fun rememberMascotMood(vm: Demo): MascotMood {
    val active = vm.active
    val compacting = vm.compacting
    val lastTurn = vm.chat.turns.lastOrNull()
    val warnPct = (vm.config?.contextWarnThreshold ?: 80).let { if (it in 50..95) it else 0 }
    val contextWarn = warnPct > 0 && vm.contextFill >= warnPct / 100f

    var celebrateDone by remember(vm.chat.session) { mutableStateOf(false) }
    var trackedActiveId by remember(vm.chat.session) { mutableStateOf<String?>(null) }

    LaunchedEffect(active?.id, lastTurn?.id, lastTurn?.stage) {
        if (active != null) {
            trackedActiveId = active.id
            celebrateDone = false
        } else if (trackedActiveId != null && lastTurn?.id == trackedActiveId && lastTurn?.stage == Stage.Done) {
            trackedActiveId = null
            celebrateDone = true
            delay(1100L)
            celebrateDone = false
        } else if (trackedActiveId != null) {
            trackedActiveId = null
            celebrateDone = false
        }
    }

    if (active != null) {
        val waitingApproval =
            active.stage == Stage.Approval || active.actions.any { it.token != null && !it.declined && it.output == null }
        if (waitingApproval) return MascotMood.Approval
        val runningTool =
            active.actions.lastOrNull()?.takeIf { it.output == null && !it.declined } != null
        val isExecutor = active.activeRole.equals("executor", ignoreCase = true)
        return if (runningTool || isExecutor) MascotMood.Executing else MascotMood.Thinking
    }
    if (compacting) return MascotMood.Thinking
    if (celebrateDone) return MascotMood.Done
    if (lastTurn?.stage == Stage.Failed) return MascotMood.Error
    if (contextWarn) return MascotMood.Warning
    return MascotMood.Idle
}

@Composable
internal fun MascotMini(
    vm: Demo,
    mood: MascotMood,
    width: Dp = 18.dp,
    modifier: Modifier = Modifier,
) {
    val motion = vm.motion
    val cycleMs =
        when (mood) {
            MascotMood.Executing -> 1350
            MascotMood.Thinking -> 1900
            MascotMood.Approval -> 1700
            else -> 3800
        }
    val clock =
        if (motion) {
            rememberInfiniteTransition(label = "MiniFloat")
                .animateFloat(
                    0f,
                    1f,
                    infiniteRepeatable(tween(cycleMs, easing = LinearEasing)),
                    label = "MiniOrbit",
                )
        } else {
            remember { mutableFloatStateOf(0f) }
        }
    val hop = remember { Animatable(0f) }
    LaunchedEffect(mood, motion) {
        if (!motion) {
            hop.snapTo(0f)
            return@LaunchedEffect
        }
        if (mood == MascotMood.Done) {
            hop.animateTo(-0.22f, tween(70))
            hop.animateTo(1f, tween(170, easing = LinearOutSlowInEasing))
            hop.animateTo(0f, spring(0.45f, 260f))
        } else if (mood == MascotMood.Approval) {
            hop.animateTo(0.42f, tween(140, easing = LinearOutSlowInEasing))
            hop.animateTo(0f, spring(0.55f, 300f))
        } else {
            hop.snapTo(0f)
        }
    }
    val gaze =
        remember(clock, mood, motion) {
            derivedStateOf {
                if (!motion) 0f
                else
                    when (mood) {
                        MascotMood.Thinking -> sin(clock.value * 2f * PI.toFloat()) * 0.9f
                        MascotMood.Executing -> sin(clock.value * 4f * PI.toFloat()) * 0.45f
                        else -> 0f
                    }
            }
        }
    Sprite(
        modifier =
            modifier.width(width).graphicsLayer {
                if (motion) {
                    val t = clock.value * 2f * PI.toFloat()
                    val bobDp =
                        when (mood) {
                            MascotMood.Executing -> abs(sin(t)) * -1.4f
                            MascotMood.Thinking -> sin(t) * 0.9f
                            MascotMood.Approval -> sin(t) * 0.7f
                            MascotMood.Error -> 0.4f
                            else -> sin(t) * 0.65f
                        }
                    val h = hop.value
                    translationY = (bobDp - 2.0f * h).dp.toPx()
                    rotationZ =
                        when (mood) {
                            MascotMood.Thinking -> sin(t) * 4.5f
                            MascotMood.Executing -> sin(t * 2f) * 3.5f
                            MascotMood.Done -> h * 8f
                            else -> 0f
                        }
                    scaleX = 1f - 0.08f * h
                    scaleY = 1f + 0.10f * h
                }
            },
        phase = clock,
        gaze = gaze,
        reading = mood == MascotMood.Executing,
        waiting = mood == MascotMood.Approval,
        happy = hop,
        mood = mood,
    )
}

@Composable
fun Sprite(
    modifier: Modifier,
    phase: State<Float>? = null,
    assembly: Animatable<Float, AnimationVector1D>? = null,
    gaze: State<Float>? = null,
    reading: Boolean = false,
    waiting: Boolean = false,
    happy: Animatable<Float, AnimationVector1D>? = null,
    mood: MascotMood = MascotMood.Idle,
) {
    val art = remember {
        listOf(
            "......cccc......",
            "....cccccccc....",
            "..bbbbbbbbbbbb..",
            ".bbbbbbbbbbbbbb.",
            ".bbbwwbbbbwwbbb.",
            ".bbbwwbbbbwwbbb.",
            "..bbbkbbbbkbbb..",
            "..bbbbkkkkbbbb..",
            "..bbbbbbbbbbbb..",
            "...bbbbbbbbbb...",
            "....bb....bb....",
            "....bb....bb....",
        )
    }
    val tint = spriteTint
    val errColor = androidx.compose.material3.MaterialTheme.colorScheme.error
    Canvas(modifier.aspectRatio(16f / 12f)) {
        val pw = size.width / 16f
        val ph = size.height / 12f
        val tick = phase?.value ?: 0f
        val blink =
            mood != MascotMood.Approval &&
                mood != MascotMood.Done &&
                (tick in 0.44f..0.467f || tick in 0.87f..0.9f)
        val build = assembly?.value ?: 1f
        val grin = mood == MascotMood.Done || (happy?.value ?: 0f) > .22f
        val eyesX = (gaze?.value ?: 0f) * pw * .5f
        val eyesY = if (reading || mood == MascotMood.Executing) ph * .45f else 0f
        val warmHighlight = waiting || mood == MascotMood.Approval
        art.forEachIndexed { y, line ->
            line.forEachIndexed { x, cell ->
                val baseInk =
                    when (cell) {
                        'b' ->
                            lerp(
                                lerp(tint, Color(0xffc8feff), .34f),
                                lerp(tint, Color(0xff5146c7), .45f),
                                ((y * 1.5f + x * .4f) / 21f).coerceIn(0f, 1f),
                            )
                        'c' -> lerp(tint, Color.White, .42f)
                        'w' -> tint
                        'k' -> Color(0xff202a3e)
                        else -> Color.Transparent
                    }
                val ink =
                    if (cell == 'k' || cell == '.') baseInk
                    else
                        when {
                            warmHighlight -> lerp(baseInk, Color(0xffffbf81), .72f)
                            mood == MascotMood.Error -> lerp(baseInk, errColor, .68f)
                            mood == MascotMood.Warning -> lerp(baseInk, Color(0xfff5b971), .38f)
                            mood == MascotMood.Executing -> lerp(baseInk, Color(0xff7ce8ff), .22f)
                            else -> baseInk
                        }
                if (cell != '.') {
                    val seed = (x * 17 + y * 41) % 23
                    val f = (build * 1.55f - seed * .025f).coerceIn(0f, 1f)
                    val spreadX = (1f - f) * pw
                    val spreadY = (1f - f) * ph
                    val start = Offset(x * pw + spreadX * (x - 8) * 2, y * ph + spreadY * (seed - 11))
                    drawRect(
                        ink,
                        start,
                        Size(pw + .5f, ph + .5f),
                        alpha = f,
                    )
                }
            }
        }

        for (x in listOf(4, 10)) {
            val at = Offset(x * pw + eyesX, 4 * ph + eyesY)
            val alpha = ((build - .6f) * 3).coerceIn(0f, 1f)
            when {
                grin -> {
                    drawRect(Color.White, at, Size(2 * pw, ph), alpha)
                    drawRect(Color.White, at + Offset(-.5f * pw, ph), Size(.65f * pw, ph), alpha)
                    drawRect(Color.White, at + Offset(1.85f * pw, ph), Size(.65f * pw, ph), alpha)
                }
                mood == MascotMood.Error -> {
                    // Calm flat resting eyes on error
                    drawRect(Color.White, at + Offset(0f, ph * .85f), Size(2 * pw, ph * .95f), alpha)
                }
                else ->
                    drawRect(
                        Color.White,
                        at + Offset(0f, if (blink) ph else 0f),
                        Size(2 * pw, if (blink) .6f * ph else 2 * ph),
                        alpha,
                    )
            }
        }
    }
}
