package dev.flashagent.mobile

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.ChevronLeft
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// Flagship Obsidian design tokens: calm borderless surfaces, 0.5dp hairlines, crisp physics.
internal object FlashMotion {
    private val ExpandEase = CubicBezierEasing(0.16f, 1f, 0.3f, 1f)
    private val CollapseEase = CubicBezierEasing(0.4f, 0f, 1f, 1f)

    val BlockEnter: EnterTransition =
        fadeIn(tween(125, easing = ExpandEase)) +
            expandVertically(tween(160, easing = ExpandEase), expandFrom = Alignment.Top)

    val BlockExit: ExitTransition =
        fadeOut(tween(70, easing = CollapseEase)) +
            shrinkVertically(tween(110, easing = CollapseEase), shrinkTowards = Alignment.Top)

    val ChevronSpec = tween<Float>(durationMillis = 130, easing = ExpandEase)
}

internal object FlashRadius {
    val Card = 16.dp
    val Control = 12.dp
    val Code = 12.dp
}

/**
 * True pixel-alpha fading edges using offscreen BlendMode.DstIn compositing.
 * Works cleanly on ANY background (solid, AMOLED, sheet, or gradient) and animates
 * smoothly as scroll boundaries engage/disengage.
 */
internal fun Modifier.verticalFadeMask(
    topFade: Dp = 24.dp,
    bottomFade: Dp = 28.dp,
    showTop: Boolean = true,
    showBottom: Boolean = true,
): Modifier = composed {
    val topStrength by animateFloatAsState(if (showTop) 1f else 0f, tween(150), label = "TopFadeMask")
    val bottomStrength by animateFloatAsState(if (showBottom) 1f else 0f, tween(150), label = "BotFadeMask")
    if (topStrength <= 0.005f && bottomStrength <= 0.005f) {
        this
    } else {
        this.graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)
            .drawWithContent {
                drawContent()
                val h = size.height
                if (h <= 1f) return@drawWithContent
                if (topStrength > 0.005f && topFade > 0.dp) {
                    val px = topFade.toPx().coerceAtMost(h * 0.45f)
                    val edgeAlpha = (1f - topStrength).coerceIn(0f, 1f)
                    drawRect(
                        brush =
                            Brush.verticalGradient(
                                0f to Color.Black.copy(alpha = edgeAlpha),
                                0.55f to Color.Black.copy(alpha = edgeAlpha + (1f - edgeAlpha) * 0.65f),
                                1f to Color.Black,
                                startY = 0f,
                                endY = px,
                            ),
                        topLeft = Offset.Zero,
                        size = Size(size.width, px),
                        blendMode = BlendMode.DstIn,
                    )
                }
                if (bottomStrength > 0.005f && bottomFade > 0.dp) {
                    val px = bottomFade.toPx().coerceAtMost(h * 0.45f)
                    val edgeAlpha = (1f - bottomStrength).coerceIn(0f, 1f)
                    val startY = h - px
                    drawRect(
                        brush =
                            Brush.verticalGradient(
                                0f to Color.Black,
                                0.45f to Color.Black.copy(alpha = edgeAlpha + (1f - edgeAlpha) * 0.65f),
                                1f to Color.Black.copy(alpha = edgeAlpha),
                                startY = startY,
                                endY = h,
                            ),
                        topLeft = Offset(0f, startY),
                        size = Size(size.width, px),
                        blendMode = BlendMode.DstIn,
                    )
                }
            }
    }
}

internal fun Modifier.horizontalFadeMask(
    leftFade: Dp = 18.dp,
    rightFade: Dp = 24.dp,
    showLeft: Boolean = true,
    showRight: Boolean = true,
): Modifier = composed {
    val leftStrength by animateFloatAsState(if (showLeft) 1f else 0f, tween(140), label = "LeftFadeMask")
    val rightStrength by animateFloatAsState(if (showRight) 1f else 0f, tween(140), label = "RightFadeMask")
    if (leftStrength <= 0.005f && rightStrength <= 0.005f) {
        this
    } else {
        this.graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)
            .drawWithContent {
                drawContent()
                val w = size.width
                if (w <= 1f) return@drawWithContent
                if (leftStrength > 0.005f && leftFade > 0.dp) {
                    val px = leftFade.toPx().coerceAtMost(w * 0.35f)
                    val edgeAlpha = (1f - leftStrength).coerceIn(0f, 1f)
                    drawRect(
                        brush =
                            Brush.horizontalGradient(
                                0f to Color.Black.copy(alpha = edgeAlpha),
                                1f to Color.Black,
                                startX = 0f,
                                endX = px,
                            ),
                        topLeft = Offset.Zero,
                        size = Size(px, size.height),
                        blendMode = BlendMode.DstIn,
                    )
                }
                if (rightStrength > 0.005f && rightFade > 0.dp) {
                    val px = rightFade.toPx().coerceAtMost(w * 0.35f)
                    val edgeAlpha = (1f - rightStrength).coerceIn(0f, 1f)
                    val startX = w - px
                    drawRect(
                        brush =
                            Brush.horizontalGradient(
                                0f to Color.Black,
                                1f to Color.Black.copy(alpha = edgeAlpha),
                                startX = startX,
                                endX = w,
                            ),
                        topLeft = Offset(startX, 0f),
                        size = Size(px, size.height),
                        blendMode = BlendMode.DstIn,
                    )
                }
            }
    }
}

@Composable
internal fun FlashDivider(
    modifier: Modifier = Modifier,
    startIndent: Dp = 0.dp,
) {
    HorizontalDivider(
        modifier = modifier.padding(start = startIndent),
        thickness = 0.5.dp,
        color = edge.copy(alpha = if (lightMode) 0.85f else 0.72f),
    )
}

@Composable
internal fun FlashSectionLabel(text: String, modifier: Modifier = Modifier) {
    Text(
        text = text.uppercase(),
        modifier = modifier.padding(horizontal = 6.dp, vertical = 4.dp),
        fontSize = 11.sp,
        fontWeight = FontWeight.SemiBold,
        letterSpacing = 0.75.sp,
        color = muted.copy(alpha = 0.78f),
    )
}

@Composable
internal fun FlashCard(
    modifier: Modifier = Modifier,
    highlighted: Boolean = false,
    backgroundColor: Color = panel,
    borderColor: Color = if (highlighted) accent.copy(0.38f) else Color.Transparent,
    radius: Dp = FlashRadius.Card,
    onClick: (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val shape = RoundedCornerShape(radius)
    val base =
        modifier
            .fillMaxWidth()
            .clip(shape)
            .background(backgroundColor)
            .then(
                if (borderColor != Color.Transparent) Modifier.border(0.8.dp, borderColor, shape)
                else Modifier
            )
            .then(
                if (onClick != null) Modifier.clickable(onClick = onClick)
                else Modifier
            )
    Column(modifier = base, content = content)
}

@Composable
internal fun FlashBadge(
    text: String,
    tint: Color = muted,
    modifier: Modifier = Modifier,
) {
    val tagShape = RoundedCornerShape(6.dp)
    Box(
        modifier =
            modifier
                .clip(tagShape)
                .background(tint.copy(alpha = if (lightMode) 0.08f else 0.12f))
                .padding(horizontal = 6.dp, vertical = 2.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = text,
            fontSize = 10.5.sp,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Medium,
            color = tint,
            maxLines = 1,
        )
    }
}

@Composable
internal fun FlashPill(
    label: String,
    selected: Boolean = false,
    icon: ImageVector? = null,
    iconTint: Color? = null,
    mono: Boolean = false,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val bg by
        animateColorAsState(
            if (selected) accent.copy(alpha = if (lightMode) 0.12f else 0.16f) else elevated,
            label = "PillBg",
        )
    val textColor by
        animateColorAsState(if (selected) accent else ink.copy(alpha = 0.88f), label = "PillInk")

    Row(
        modifier =
            modifier
                .clip(CircleShape)
                .background(bg)
                .clickable(onClick = onClick)
                .padding(horizontal = 12.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
    ) {
        if (icon != null) {
            Icon(
                icon,
                null,
                Modifier.size(14.dp),
                tint = iconTint ?: if (selected) accent else muted,
            )
        }
        Text(
            text = label,
            fontSize = 12.5.sp,
            fontFamily = if (mono) FontFamily.Monospace else FontFamily.Default,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
            color = textColor,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
internal fun <T> FlashSegment(
    options: List<Pair<T, String>>,
    selected: T,
    modifier: Modifier = Modifier,
    onSelect: (T) -> Unit,
) {
    Row(
        modifier =
            modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(FlashRadius.Control))
                .background(elevated)
                .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        options.forEach { (value, label) ->
            val active = value == selected
            val bg by
                animateColorAsState(
                    if (active) panel else Color.Transparent,
                    label = "SegBg",
                )
            Box(
                modifier =
                    Modifier.weight(1f)
                        .clip(RoundedCornerShape(9.dp))
                        .background(bg)
                        .clickable { onSelect(value) }
                        .padding(vertical = 9.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label,
                    fontSize = 13.sp,
                    fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium,
                    color = if (active) ink else muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
internal fun FlashField(
    value: String,
    onValueChange: (String) -> Unit,
    label: String? = null,
    placeholder: String = "",
    leadingIcon: ImageVector? = null,
    singleLine: Boolean = true,
    minLines: Int = 1,
    maxLines: Int = if (singleLine) 1 else 10,
    mono: Boolean = false,
    visualTransformation: VisualTransformation = VisualTransformation.None,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    modifier: Modifier = Modifier,
) {
    var focused by remember { mutableStateOf(false) }
    val borderColor by
        animateColorAsState(
            if (focused) strongEdge else Color.Transparent,
            label = "FieldBorder",
        )
    Column(modifier = modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(5.dp)) {
        if (!label.isNullOrBlank()) {
            Text(
                label,
                fontSize = 12.sp,
                fontWeight = FontWeight.Medium,
                color = if (focused) ink else muted,
                modifier = Modifier.padding(start = 2.dp),
            )
        }
        val shape = RoundedCornerShape(FlashRadius.Control)
        Row(
            modifier =
                Modifier.fillMaxWidth()
                    .clip(shape)
                    .background(elevated)
                    .then(
                        if (borderColor != Color.Transparent) Modifier.border(1.dp, borderColor, shape)
                        else Modifier
                    )
                    .padding(horizontal = 13.dp, vertical = 11.dp),
            verticalAlignment = if (singleLine) Alignment.CenterVertically else Alignment.Top,
            horizontalArrangement = Arrangement.spacedBy(9.dp),
        ) {
            if (leadingIcon != null) {
                Icon(
                    leadingIcon,
                    null,
                    Modifier.size(17.dp),
                    tint = if (focused) ink else muted,
                )
            }
            BasicTextField(
                value = value,
                onValueChange = onValueChange,
                singleLine = singleLine,
                minLines = minLines,
                maxLines = maxLines,
                visualTransformation = visualTransformation,
                keyboardOptions = keyboardOptions,
                cursorBrush = SolidColor(accent),
                textStyle =
                    TextStyle(
                        color = ink,
                        fontSize = if (mono) 13.5.sp else 14.5.sp,
                        fontFamily = if (mono) FontFamily.Monospace else FontFamily.Default,
                        lineHeight = 20.sp,
                    ),
                modifier = Modifier.weight(1f).onFocusChanged { focused = it.isFocused },
                decorationBox = { inner ->
                    Box {
                        if (value.isEmpty() && placeholder.isNotEmpty()) {
                            Text(
                                placeholder,
                                color = muted.copy(0.68f),
                                fontSize = if (mono) 13.5.sp else 14.5.sp,
                                fontFamily = if (mono) FontFamily.Monospace else FontFamily.Default,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        inner()
                    }
                },
            )
        }
    }
}

@Composable
internal fun FlashButton(
    text: String,
    modifier: Modifier = Modifier,
    primary: Boolean = true,
    danger: Boolean = false,
    enabled: Boolean = true,
    loading: Boolean = false,
    icon: ImageVector? = null,
    onClick: () -> Unit,
) {
    val shape = RoundedCornerShape(FlashRadius.Control)
    val bgColor =
        when {
            !enabled -> elevated.copy(0.55f)
            danger && primary -> MaterialTheme.colorScheme.error
            primary -> accent
            danger -> MaterialTheme.colorScheme.error.copy(alpha = 0.12f)
            else -> elevated
        }
    val contentColor =
        when {
            !enabled -> muted.copy(0.55f)
            danger && !primary -> MaterialTheme.colorScheme.error
            primary -> MaterialTheme.colorScheme.onPrimary
            else -> ink
        }

    Row(
        modifier =
            modifier
                .height(44.dp)
                .clip(shape)
                .background(bgColor)
                .clickable(enabled = enabled && !loading, onClick = onClick)
                .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
    ) {
        if (loading) {
            CircularProgressIndicator(
                Modifier.size(16.dp),
                strokeWidth = 2.dp,
                color = contentColor,
            )
            Spacer(Modifier.width(8.dp))
        } else if (icon != null) {
            Icon(icon, null, Modifier.size(17.dp), tint = contentColor)
            Spacer(Modifier.width(7.dp))
        }
        Text(
            text = text,
            fontSize = 14.sp,
            fontWeight = FontWeight.SemiBold,
            color = contentColor,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
internal fun FlashToggle(
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val track by
        animateColorAsState(if (checked) accent else strongEdge.copy(0.6f), label = "ToggleTrack")
    val thumbOffset by
        animateDpAsState(if (checked) 18.dp else 2.dp, spring(0.75f, 480f), label = "ToggleThumb")
    Box(
        modifier =
            modifier
                .size(width = 40.dp, height = 24.dp)
                .clip(CircleShape)
                .background(track)
                .clickable { onCheckedChange(!checked) },
        contentAlignment = Alignment.CenterStart,
    ) {
        Box(
            Modifier.offset(x = thumbOffset)
                .size(20.dp)
                .clip(CircleShape)
                .background(if (checked) MaterialTheme.colorScheme.onPrimary else Color.White)
        )
    }
}

@Composable
internal fun FlashToggleRow(
    title: String,
    subtitle: String = "",
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    Row(
        Modifier.fillMaxWidth()
            .clickable { onCheckedChange(!checked) }
            .padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, fontSize = 14.5.sp, fontWeight = FontWeight.Medium, color = ink)
            if (subtitle.isNotBlank()) {
                Text(subtitle, fontSize = 12.sp, color = muted, lineHeight = 16.sp)
            }
        }
        FlashToggle(checked = checked, onCheckedChange = onCheckedChange)
    }
}

@Composable
internal fun FlashBackHeader(title: String, subtitle: String? = null, onBack: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        IconButton(
            onClick = onBack,
            modifier = Modifier.size(34.dp),
        ) {
            Icon(Icons.Rounded.ChevronLeft, tr("Назад", "Back"), Modifier.size(22.dp), tint = ink)
        }
        Column(Modifier.weight(1f)) {
            Text(title, fontSize = 17.sp, fontWeight = FontWeight.SemiBold, color = ink)
            if (!subtitle.isNullOrBlank()) {
                Text(
                    subtitle,
                    fontSize = 12.sp,
                    color = muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
internal fun FlashRow(
    icon: ImageVector,
    title: String,
    info: String = "",
    selected: Boolean = false,
    showChevron: Boolean = false,
    trailing: String? = null,
    onClick: () -> Unit,
) {
    val shape = RoundedCornerShape(12.dp)
    Row(
        Modifier.fillMaxWidth()
            .clip(shape)
            .then(
                if (selected)
                    Modifier.background(accent.copy(alpha = if (lightMode) 0.08f else 0.11f))
                else Modifier
            )
            .clickable(onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(13.dp),
    ) {
        Icon(
            icon,
            null,
            Modifier.size(20.dp),
            tint = if (selected) accent else muted,
        )
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                title,
                fontSize = 14.5.sp,
                fontWeight = FontWeight.Medium,
                color = ink,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            if (info.isNotEmpty()) {
                Text(
                    info,
                    color = muted,
                    fontSize = 12.sp,
                    lineHeight = 16.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (!trailing.isNullOrBlank()) {
            Text(
                trailing,
                fontSize = 12.sp,
                fontFamily = FontFamily.Monospace,
                color = muted,
                maxLines = 1,
            )
        }
        AnimatedVisibility(selected, enter = scaleIn() + fadeIn(), exit = scaleOut() + fadeOut()) {
            Icon(Icons.Rounded.Check, tr("Выбрано", "Selected"), Modifier.size(18.dp), tint = accent)
        }
        if (showChevron && !selected) {
            Icon(Icons.Rounded.ChevronRight, null, Modifier.size(18.dp), tint = muted.copy(0.55f))
        }
    }
}
