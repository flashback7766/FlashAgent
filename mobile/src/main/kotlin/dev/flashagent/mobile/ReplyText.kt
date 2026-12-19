package dev.flashagent.mobile

import android.content.ClipData
import androidx.compose.animation.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.toClipEntry
import androidx.compose.ui.text.*
import androidx.compose.ui.text.font.*
import androidx.compose.ui.unit.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

internal sealed interface ReplyBlock {
    data class Prose(val text: String) : ReplyBlock
    data class Code(val text: String, val language: String) : ReplyBlock
    data class Table(val headers: List<String>, val rows: List<List<String>>) : ReplyBlock
    data class Quote(val text: String) : ReplyBlock
    data object Rule : ReplyBlock
}

private val tableSeparator = Regex("""^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)+\|?\s*$""")
private val hrPattern = Regex("""^\s*([-*_])\1{2,}\s*$""")

private fun splitTableRow(line: String): List<String> {
    var s = line.trim()
    if (s.startsWith("|")) s = s.drop(1)
    if (s.endsWith("|")) s = s.dropLast(1)
    return s.split("|").map { it.trim() }
}

private fun looksLikeTableRow(line: String): Boolean {
    val t = line.trim()
    return t.contains('|') && splitTableRow(t).size >= 2
}

// Parses fenced code blocks, Markdown tables, blockquotes, horizontal rules, and prose.
internal fun replyBlocks(text: String): List<ReplyBlock> = buildList {
    val lines = text.lines()
    var i = 0
    val prose = mutableListOf<String>()
    fun flushProse() {
        val raw = prose.joinToString("\n").trim()
        if (raw.isNotEmpty()) add(ReplyBlock.Prose(raw))
        prose.clear()
    }

    while (i < lines.size) {
        val line = lines[i]
        val trimmed = line.trimStart()

        // Fenced code block (keeps streaming open fence as Code)
        if (trimmed.startsWith("```")) {
            flushProse()
            val lang = trimmed.drop(3).trim().take(30)
            i++
            val code = mutableListOf<String>()
            while (i < lines.size && !lines[i].trimStart().startsWith("```")) {
                code.add(lines[i])
                i++
            }
            if (i < lines.size) i++
            add(ReplyBlock.Code(code.joinToString("\n"), lang))
            continue
        }

        // Markdown table: header row + separator row (+ optional body rows)
        if (
            i + 1 < lines.size &&
                looksLikeTableRow(line) &&
                tableSeparator.matches(lines[i + 1])
        ) {
            flushProse()
            val headers = splitTableRow(line)
            i += 2
            val rows = mutableListOf<List<String>>()
            while (i < lines.size && looksLikeTableRow(lines[i]) && lines[i].isNotBlank()) {
                val cells = splitTableRow(lines[i])
                val normalized =
                    if (cells.size >= headers.size) cells.take(headers.size)
                    else cells + List(headers.size - cells.size) { "" }
                rows.add(normalized)
                i++
            }
            add(ReplyBlock.Table(headers, rows))
            continue
        }

        // Orphan pipe-table rows without separator (e.g. partial stream or loose markdown table)
        if (
            trimmed.startsWith("|") &&
                trimmed.endsWith("|") &&
                splitTableRow(trimmed).size >= 2
        ) {
            flushProse()
            val allRows = mutableListOf<List<String>>()
            while (
                i < lines.size &&
                    lines[i].trim().startsWith("|") &&
                    lines[i].trim().endsWith("|")
            ) {
                if (!tableSeparator.matches(lines[i])) {
                    allRows.add(splitTableRow(lines[i]))
                }
                i++
            }
            if (allRows.size == 1) {
                add(ReplyBlock.Table(emptyList(), allRows))
            } else if (allRows.size > 1) {
                val cols = allRows.maxOf { it.size }
                val norm = allRows.map { r -> r + List((cols - r.size).coerceAtLeast(0)) { "" } }
                add(ReplyBlock.Table(norm.first(), norm.drop(1)))
            }
            continue
        }

        // Horizontal rule
        if (hrPattern.matches(line)) {
            flushProse()
            add(ReplyBlock.Rule)
            i++
            continue
        }

        // Blockquote
        if (trimmed.startsWith("> ")) {
            flushProse()
            val quote = mutableListOf<String>()
            while (i < lines.size && lines[i].trimStart().startsWith(">")) {
                quote.add(lines[i].trimStart().removePrefix(">").trimStart())
                i++
            }
            add(ReplyBlock.Quote(quote.joinToString("\n").trim()))
            continue
        }

        prose.add(line)
        i++
    }
    flushProse()
}

private val inlinePattern = Regex("""`([^`]+)`|\*\*([^*]+)\*\*|~~([^~]+)~~|\*([^*]+)\*|\[([^\]]+)]\(([^)]+)\)""")
private val heading = Regex("^(#{1,6}) +")
private val bullet = Regex("^(\\s*)[-*] +")

internal fun richText(raw: String, codePillBg: Color, codeInk: Color) = buildAnnotatedString {
    raw.lineSequence().forEachIndexed { index, line ->
        if (index > 0) append('\n')
        val hMatch = heading.find(line)
        val level = hMatch?.groupValues?.get(1)?.length ?: 0
        val body =
            line.replaceFirst(heading, "").replace(bullet) { m -> "${m.groupValues[1]}•  " }
        if (level > 0) {
            val size =
                when (level) {
                    1 -> 18.5.sp
                    2 -> 17.sp
                    else -> 15.5.sp
                }
            pushStyle(SpanStyle(fontWeight = FontWeight.SemiBold, fontSize = size))
        }
        var cursor = 0
        for (match in inlinePattern.findAll(body)) {
            append(body.substring(cursor, match.range.first))
            val code = match.groups[1]?.value
            val bold = match.groups[2]?.value
            val strike = match.groups[3]?.value
            val italic = match.groups[4]?.value
            val linkText = match.groups[5]?.value
            when {
                code != null ->
                    withStyle(
                        SpanStyle(
                            fontFamily = FontFamily.Monospace,
                            fontSize = 13.5.sp,
                            color = codeInk,
                            background = codePillBg,
                        )
                    ) {
                        append(" $code ")
                    }
                bold != null ->
                    withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(bold) }
                strike != null ->
                    withStyle(
                        SpanStyle(textDecoration = androidx.compose.ui.text.style.TextDecoration.LineThrough)
                    ) {
                        append(strike)
                    }
                italic != null ->
                    withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { append(italic) }
                linkText != null ->
                    withStyle(
                        SpanStyle(
                            textDecoration = androidx.compose.ui.text.style.TextDecoration.Underline,
                            fontWeight = FontWeight.Medium,
                        )
                    ) {
                        append(linkText)
                    }
            }
            cursor = match.range.last + 1
        }
        append(body.substring(cursor))
        if (level > 0) pop()
    }
}

internal fun applyStreamingFade(
    styled: AnnotatedString,
    baseColor: Color,
    tailChars: Int = 20,
): AnnotatedString {
    val len = styled.length
    if (len == 0) return styled
    val fadeLen = minOf(len, tailChars)
    val start = len - fadeLen
    return buildAnnotatedString {
        append(styled)
        for (i in 0 until fadeLen) {
            val t = (fadeLen - i).toFloat() / fadeLen.toFloat() // 1f at oldest faded -> 0f at newest edge
            val eased = t * t * (3f - 2f * t)
            val alpha = (0.16f + 0.84f * eased).coerceIn(0.16f, 1f)
            addStyle(
                SpanStyle(color = baseColor.copy(alpha = baseColor.alpha * alpha)),
                start + i,
                start + i + 1,
            )
        }
    }
}

@Composable
internal fun ReplyText(
    raw: String,
    onSaveCode: ((code: String, language: String) -> Unit)? = null,
    streaming: Boolean = false,
) {
    val baseInk = ink.copy(alpha = 0.94f)
    val latestRaw by rememberUpdatedState(raw)
    var revealed by remember { mutableFloatStateOf(if (streaming) 0f else raw.length.toFloat()) }
    // Continuous 120Hz glide during streaming; when not streaming, also re-sync if raw.length changes.
    val syncKey = if (streaming) -1 else raw.length
    LaunchedEffect(streaming, syncKey) {
        if (!streaming) {
            val target = latestRaw.length.toFloat()
            if (revealed < target && target - revealed <= 400f) {
                var lastNs = 0L
                while (revealed < latestRaw.length.toFloat()) {
                    withFrameNanos { ns ->
                        if (lastNs == 0L) {
                            lastNs = ns
                            return@withFrameNanos
                        }
                        val dt = ((ns - lastNs) / 1_000_000_000f).coerceIn(0.001f, 0.05f)
                        lastNs = ns
                        val goal = latestRaw.length.toFloat()
                        val backlog = goal - revealed
                        val speed = (backlog * 18f + 180f).coerceIn(180f, 2400f)
                        revealed = (revealed + speed * dt).coerceAtMost(goal)
                    }
                }
            } else {
                revealed = target
            }
            return@LaunchedEffect
        }
        var lastNs = 0L
        while (true) {
            withFrameNanos { ns ->
                if (lastNs == 0L) {
                    lastNs = ns
                    return@withFrameNanos
                }
                val dt = ((ns - lastNs) / 1_000_000_000f).coerceIn(0.001f, 0.05f)
                lastNs = ns
                val target = latestRaw.length.toFloat()
                if (revealed > target) {
                    revealed = target
                } else if (revealed < target) {
                    val backlog = target - revealed
                    val speed = (backlog * 12f + 56f).coerceIn(56f, 1200f)
                    revealed = (revealed + speed * dt).coerceAtMost(target)
                }
            }
        }
    }
    val visibleRaw =
        if (!streaming && revealed >= raw.length) raw
        else {
            val end = revealed.toInt().coerceIn(0, raw.length)
            val safeEnd =
                if (end < raw.length && end > 0 && Character.isHighSurrogate(raw[end - 1])) end - 1
                else end
            raw.substring(0, safeEnd)
        }
    val stillRevealing = (streaming || revealed < raw.length) && visibleRaw.isNotEmpty()
    val blocks = remember(visibleRaw) { replyBlocks(visibleRaw) }
    val codeBg = elevated
    val codeInk = ink
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        blocks.forEachIndexed { idx, block ->
            val isTailBlock = stillRevealing && idx == blocks.lastIndex
            when (block) {
                is ReplyBlock.Prose -> {
                    val styled = remember(block.text, codeBg, codeInk) { richText(block.text, codeBg, codeInk) }
                    val displayText =
                        if (isTailBlock) remember(styled, baseInk) { applyStreamingFade(styled, baseInk, 24) }
                        else styled
                    SelectionContainer {
                        Text(
                            displayText,
                            color = baseInk,
                            fontSize = 15.5.sp,
                            lineHeight = 24.sp,
                            letterSpacing = (-0.1).sp,
                        )
                    }
                }
                is ReplyBlock.Code -> CodePanel(block, onSaveCode)
                is ReplyBlock.Table -> TablePanel(block)
                is ReplyBlock.Quote -> QuotePanel(block.text)
                ReplyBlock.Rule -> FlashDivider(Modifier.padding(vertical = 4.dp))
            }
        }
    }
}

@Composable
private fun TablePanel(table: ReplyBlock.Table) {
    val codeBg = elevated
    val codeInk = ink
    val scroll = rememberScrollState()
    val cols =
        maxOf(
            table.headers.size,
            table.rows.maxOfOrNull { it.size } ?: 0,
        )
    if (cols == 0) return

    val fitWidth = cols <= 2

    @Composable
    fun RowScope.cellMod(idx: Int): Modifier =
        if (fitWidth) Modifier.weight(if (cols == 2 && idx == 0) 0.34f else if (cols == 2) 0.66f else 1f)
        else Modifier.widthIn(min = if (idx == 0) 96.dp else 135.dp, max = 220.dp)

    FlashCard(radius = FlashRadius.Code, backgroundColor = panel) {
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val containerModifier =
                if (fitWidth) Modifier.fillMaxWidth()
                else
                    Modifier.horizontalFadeMask(
                            leftFade = 14.dp,
                            rightFade = 24.dp,
                            showLeft = scroll.canScrollBackward,
                            showRight = scroll.canScrollForward,
                        )
                        .horizontalScroll(scroll)
                        .widthIn(min = maxWidth)
                        .width(IntrinsicSize.Max)
            Column(containerModifier) {
                if (table.headers.isNotEmpty()) {
                    Row(
                        Modifier.fillMaxWidth()
                            .background(elevated)
                            .padding(horizontal = 12.dp, vertical = 9.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        (0 until cols).forEach { idx ->
                            val h = table.headers.getOrElse(idx) { "" }
                            val styled = remember(h, codeBg, codeInk) { richText(h, codeBg, codeInk) }
                            Text(
                                styled,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.SemiBold,
                                color = muted,
                                modifier = cellMod(idx),
                            )
                        }
                    }
                    HorizontalDivider(color = edge)
                }
                table.rows.forEachIndexed { rIdx, row ->
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 9.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        (0 until cols).forEach { idx ->
                            val cell = row.getOrElse(idx) { "" }
                            val styled = remember(cell, codeBg, codeInk) { richText(cell, codeBg, codeInk) }
                            SelectionContainer(modifier = cellMod(idx)) {
                                Text(
                                    styled,
                                    fontSize = 13.sp,
                                    lineHeight = 18.sp,
                                    color = if (idx == 0) ink else ink.copy(alpha = 0.88f),
                                    fontWeight = if (idx == 0) FontWeight.Medium else FontWeight.Normal,
                                )
                            }
                        }
                    }
                    if (rIdx < table.rows.lastIndex) {
                        HorizontalDivider(color = edge.copy(alpha = 0.65f))
                    }
                }
            }
        }
    }
}

@Composable
private fun QuotePanel(text: String) {
    val codeBg = elevated
    val codeInk = ink
    val styled = remember(text, codeBg, codeInk) { richText(text, codeBg, codeInk) }
    Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min)) {
        Box(Modifier.width(2.5.dp).fillMaxHeight().clip(RoundedCornerShape(2.dp)).background(accent.copy(0.6f)))
        SelectionContainer {
            Text(
                styled,
                Modifier.padding(start = 12.dp, top = 2.dp, bottom = 2.dp),
                color = muted,
                fontSize = 14.sp,
                lineHeight = 21.sp,
            )
        }
    }
}

@Composable
private fun CodePanel(
    block: ReplyBlock.Code,
    onSaveCode: ((code: String, language: String) -> Unit)? = null,
) {
    val en = LocalEnglish.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    var copied by remember(block.text) { mutableStateOf(false) }
    FlashCard(radius = FlashRadius.Code, backgroundColor = panel) {
        Row(
            Modifier.fillMaxWidth()
                .background(elevated.copy(0.55f))
                .padding(start = 13.dp, end = 4.dp, top = 2.dp, bottom = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                block.language.ifBlank { tr(en, "код", "code") },
                Modifier.weight(1f),
                fontFamily = FontFamily.Monospace,
                color = muted,
                fontSize = 11.5.sp,
            )
            if (onSaveCode != null && block.text.isNotBlank()) {
                IconButton(
                    { onSaveCode(block.text, block.language) },
                    Modifier.size(34.dp).springPress(),
                ) {
                    Icon(
                        Icons.Rounded.SaveAlt,
                        tr(en, "Сохранить в проект", "Save to project"),
                        Modifier.size(15.dp),
                        muted,
                    )
                }
            }
            IconButton(
                {
                    scope.launch {
                        clipboard.setClipEntry(
                            ClipData.newPlainText("Code", block.text).toClipEntry()
                        )
                        copied = true
                        delay(1200)
                        copied = false
                    }
                },
                Modifier.size(34.dp).springPress(),
            ) {
                AnimatedContent(copied, label = "Copy code") { ok ->
                    Icon(
                        if (ok) Icons.Rounded.Check else Icons.Rounded.ContentCopy,
                        tr(en, "Скопировать код", "Copy code"),
                        Modifier.size(15.dp),
                        if (ok) mint else muted,
                    )
                }
            }
        }
        HorizontalDivider(color = edge)
        val highlighted = rememberHighlightedCode(block.text, block.language)
        val codeScroll = rememberScrollState()
        SelectionContainer {
            Text(
                highlighted,
                Modifier.horizontalFadeMask(
                        leftFade = 14.dp,
                        rightFade = 24.dp,
                        showLeft = codeScroll.canScrollBackward,
                        showRight = codeScroll.canScrollForward,
                    )
                    .horizontalScroll(codeScroll)
                    .padding(13.dp),
                color = ink,
                fontFamily = FontFamily.Monospace,
                fontSize = 12.5.sp,
                lineHeight = 19.sp,
                softWrap = false,
            )
        }
    }
}

@Composable
internal fun ActivityLine(vm: Demo, label: String) {
    Row(
        Modifier.height(30.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (vm.showMascot) {
            MascotMini(vm = vm, mood = rememberMascotMood(vm), width = 18.dp)
        } else if (vm.motion) {
            CircularProgressIndicator(Modifier.size(13.dp), color = accent, strokeWidth = 1.6.dp)
        } else {
            Icon(Icons.Rounded.MoreHoriz, null, Modifier.size(15.dp), muted)
        }
        Swap(label) { Text(it, color = muted, fontSize = 13.sp) }
    }
}

internal const val REASONING_PREVIEW_LINES = 8
internal const val REASONING_PREVIEW_MAX_CHARS = 1200

internal data class ReasoningPreview(val text: String, val truncated: Boolean)

internal fun tailReasoningPreview(
    raw: String,
    maxLines: Int = REASONING_PREVIEW_LINES,
    maxChars: Int = REASONING_PREVIEW_MAX_CHARS,
): ReasoningPreview {
    if (raw.isEmpty()) return ReasoningPreview("", false)
    val normalized = raw.replace("\r\n", "\n").replace('\r', '\n').trimEnd('\n')
    if (normalized.isEmpty()) return ReasoningPreview("", false)
    val charCut = normalized.length > maxChars
    var slice =
        if (charCut) {
            var start = normalized.length - maxChars
            if (start in 1 until normalized.length && normalized[start].isLowSurrogate()) {
                start++
            }
            val nl = normalized.indexOf('\n', start)
            val sp = normalized.indexOf(' ', start)
            val snap =
                when {
                    nl != -1 && nl - start < 160 -> nl + 1
                    sp != -1 && sp - start < 60 -> sp + 1
                    else -> start
                }
            normalized.substring(snap.coerceIn(0, normalized.length))
        } else {
            normalized
        }
    val lines = slice.split('\n')
    val lineCut = lines.size > maxLines
    if (lineCut) {
        slice = lines.takeLast(maxLines).joinToString("\n")
    }
    val trimmed = slice.trimStart('\n')
    val actuallyTruncated = charCut || lineCut || trimmed.length < normalized.length
    return ReasoningPreview(trimmed, actuallyTruncated)
}

@Composable
internal fun ProviderReasoning(block: ReasoningBlock, streaming: Boolean, tap: () -> Unit) {
    val en = LocalEnglish.current
    var expanded by remember(block) { mutableStateOf(false) }
    var lineOverflow by remember(block) { mutableStateOf(false) }
    var nowMs by remember(block) { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(block, streaming) {
        if (!streaming) return@LaunchedEffect
        while (true) {
            nowMs = System.currentTimeMillis()
            delay(500)
        }
    }
    val elapsedSec =
        if (block.finishedAtMs > block.startedAtMs) {
            ((block.finishedAtMs - block.startedAtMs) / 1000L).toInt()
        } else if (streaming && block.startedAtMs > 0L) {
            ((nowMs - block.startedAtMs) / 1000L).toInt().coerceAtLeast(0)
        } else {
            0
        }
    val preview =
        remember(block.value) {
            tailReasoningPreview(block.value)
        }
    val hasMore = preview.truncated || lineOverflow
    val maxPreviewHeight = with(LocalDensity.current) { (20.sp * REASONING_PREVIEW_LINES).toDp() }
    val chevronAngle by
        androidx.compose.animation.core.animateFloatAsState(
            if (expanded) 180f else 0f,
            FlashMotion.ChevronSpec,
            label = "ReasonChevron",
        )
    val suffix =
        when {
            elapsedSec > 0 -> tr(en, " · ${elapsedSec}с", " · ${elapsedSec}s")
            !streaming && block.value.length >= 200 ->
                tr(en, " · ${block.value.length} симв.", " · ${block.value.length} chars")
            else -> ""
        }
    val showBody = expanded || (streaming && block.value.isNotEmpty())
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.fillMaxWidth()
                .clip(RoundedCornerShape(10.dp))
                .clickable {
                    tap()
                    expanded = !expanded
                }
                .padding(vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (streaming)
                CircularProgressIndicator(
                    Modifier.size(13.dp),
                    color = accent,
                    strokeWidth = 1.6.dp,
                )
            else Icon(Icons.Rounded.AutoAwesome, null, Modifier.size(15.dp), muted)
            Text(
                (if (streaming) tr(en, "Размышляю", "Thinking") else tr(en, "Размышления", "Reasoning")) + suffix,
                fontSize = 13.sp,
                fontWeight = FontWeight.Medium,
                color = muted,
            )
            Icon(
                Icons.Rounded.ExpandMore,
                tr(en, "Размышления", "Reasoning"),
                Modifier.size(16.dp).then(Modifier.graphicsLayer { rotationZ = chevronAngle }),
                muted,
            )
        }
        AnimatedVisibility(
            visible = showBody,
            enter = FlashMotion.BlockEnter,
            exit = FlashMotion.BlockExit,
        ) {
            Row(
                Modifier.fillMaxWidth()
                    .height(IntrinsicSize.Min)
                    .padding(start = 6.dp, bottom = 8.dp)
            ) {
                Box(Modifier.width(1.5.dp).fillMaxHeight().background(edge))
                val isPreview = !expanded && streaming
                val textBoxModifier =
                    if (isPreview) {
                        Modifier.weight(1f)
                            .padding(start = 13.dp)
                            .heightIn(max = maxPreviewHeight)
                            .clipToBounds()
                            .verticalFadeMask(
                                topFade = 28.dp,
                                bottomFade = 0.dp,
                                showTop = hasMore,
                                showBottom = false,
                            )
                    } else {
                        Modifier.weight(1f).padding(start = 13.dp)
                    }
                Box(
                    textBoxModifier,
                    contentAlignment = if (isPreview) Alignment.BottomStart else Alignment.TopStart,
                ) {
                    SelectionContainer {
                        Text(
                            if (isPreview) preview.text else block.value,
                            if (isPreview) {
                                Modifier.fillMaxWidth().wrapContentHeight(
                                    align = Alignment.Bottom,
                                    unbounded = true,
                                )
                            } else {
                                Modifier.fillMaxWidth()
                            },
                            fontSize = 13.sp,
                            lineHeight = 20.sp,
                            color = muted,
                            onTextLayout = { layout ->
                                if (isPreview) {
                                    lineOverflow = layout.lineCount > REASONING_PREVIEW_LINES
                                }
                            },
                        )
                    }
                }
            }
        }
    }
}
