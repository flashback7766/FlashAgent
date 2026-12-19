package dev.flashagent.mobile

import android.content.ClipData
import androidx.compose.animation.*
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.toClipEntry
import androidx.compose.ui.text.*
import androidx.compose.ui.text.font.*
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

internal sealed class DiffLine {
    data class Context(val lineNo: Int, val text: String) : DiffLine()
    data class Added(val lineNo: Int, val text: String, val ranges: List<IntRange> = emptyList()) : DiffLine()
    data class Removed(val lineNo: Int, val text: String, val ranges: List<IntRange> = emptyList()) : DiffLine()
    data class Hunk(val text: String) : DiffLine()
}

internal data class DiffFile(
    val path: String,
    val isNew: Boolean,
    val isDeleted: Boolean,
    val added: Int,
    val removed: Int,
    val lines: List<DiffLine>,
)

/**
 * Computes changed character ranges between two paired lines using token-level
 * common prefix and suffix trimming for crisp Codex-style inline highlights.
 */
internal fun computeInlineDiffRanges(oldText: String, newText: String): Pair<List<IntRange>, List<IntRange>> {
    if (oldText == newText) return emptyList<IntRange>() to emptyList()
    if (oldText.isEmpty()) return emptyList<IntRange>() to listOf(0 until newText.length)
    if (newText.isEmpty()) return listOf(0 until oldText.length) to emptyList()

    fun tokenize(s: String): List<IntRange> {
        val out = mutableListOf<IntRange>()
        var i = 0
        while (i < s.length) {
            val start = i
            val isWord = s[i].isLetterOrDigit() || s[i] == '_'
            val isSpace = s[i].isWhitespace()
            i++
            while (i < s.length) {
                val cw = s[i].isLetterOrDigit() || s[i] == '_'
                val cs = s[i].isWhitespace()
                if (cw != isWord || cs != isSpace) break
                i++
            }
            out += start until i
        }
        return out
    }

    val oldTok = tokenize(oldText)
    val newTok = tokenize(newText)
    var prefix = 0
    while (prefix < oldTok.size && prefix < newTok.size &&
        oldText.substring(oldTok[prefix]) == newText.substring(newTok[prefix])
    ) {
        prefix++
    }
    var suffix = 0
    while (suffix < oldTok.size - prefix && suffix < newTok.size - prefix &&
        oldText.substring(oldTok[oldTok.size - 1 - suffix]) ==
        newText.substring(newTok[newTok.size - 1 - suffix])
    ) {
        suffix++
    }

    val oldEnd = oldTok.size - suffix
    val newEnd = newTok.size - suffix
    // Also mark individual matching interior tokens as unchanged for cleaner pill highlights
    val oldRanges = mutableListOf<IntRange>()
    val newRanges = mutableListOf<IntRange>()
    if (prefix < oldEnd && prefix < newEnd) {
        // Fine-grained interior comparison using LCS on short lines (<= 80 tokens)
        val a = oldTok.subList(prefix, oldEnd)
        val b = newTok.subList(prefix, newEnd)
        if (a.size <= 64 && b.size <= 64) {
            val dp = Array(a.size + 1) { IntArray(b.size + 1) }
            for (i in a.lastIndex downTo 0) {
                for (j in b.lastIndex downTo 0) {
                    dp[i][j] =
                        if (oldText.substring(a[i]) == newText.substring(b[j])) dp[i + 1][j + 1] + 1
                        else maxOf(dp[i + 1][j], dp[i][j + 1])
                }
            }
            var i = 0
            var j = 0
            while (i < a.size && j < b.size) {
                if (oldText.substring(a[i]) == newText.substring(b[j])) {
                    i++
                    j++
                } else if (dp[i + 1][j] >= dp[i][j + 1]) {
                    oldRanges += a[i]
                    i++
                } else {
                    newRanges += b[j]
                    j++
                }
            }
            while (i < a.size) {
                oldRanges += a[i++]
            }
            while (j < b.size) {
                newRanges += b[j++]
            }
        } else {
            oldRanges += a.first().first..a.last().last
            newRanges += b.first().first..b.last().last
        }
    } else {
        if (prefix < oldEnd) oldRanges += oldTok[prefix].first..oldTok[oldEnd - 1].last
        if (prefix < newEnd) newRanges += newTok[prefix].first..newTok[newEnd - 1].last
    }
    return mergeRanges(oldRanges) to mergeRanges(newRanges)
}

private fun mergeRanges(ranges: List<IntRange>): List<IntRange> {
    if (ranges.size <= 1) return ranges
    val sorted = ranges.sortedBy { it.first }
    val out = mutableListOf(sorted.first())
    for (i in 1 until sorted.size) {
        val prev = out.last()
        val cur = sorted[i]
        if (cur.first <= prev.last + 1) {
            out[out.lastIndex] = prev.first..maxOf(prev.last, cur.last)
        } else {
            out += cur
        }
    }
    return out
}

internal fun parseUnifiedDiffFiles(diff: String): List<DiffFile> {
    if (diff.isBlank()) return emptyList()
    val files = mutableListOf<DiffFile>()
    val hunkRegex = Regex("""^@@\s+-(\d+)(?:,\d+)?\s+\+(\d+)(?:,\d+)?\s+@@""")

    var curPath: String? = null
    var isNew = false
    var isDeleted = false
    var added = 0
    var removed = 0
    var lines = mutableListOf<DiffLine>()
    var oldNo = 1
    var newNo = 1
    var inHunk = false

    fun applyInlineHighlights(rawLines: MutableList<DiffLine>) {
        var idx = 0
        while (idx < rawLines.size) {
            if (rawLines[idx] is DiffLine.Removed) {
                val remStart = idx
                while (idx < rawLines.size && rawLines[idx] is DiffLine.Removed) idx++
                val remEnd = idx
                val addStart = idx
                while (idx < rawLines.size && rawLines[idx] is DiffLine.Added) idx++
                val addEnd = idx
                val pairs = minOf(remEnd - remStart, addEnd - addStart)
                for (p in 0 until pairs) {
                    val r = rawLines[remStart + p] as DiffLine.Removed
                    val a = rawLines[addStart + p] as DiffLine.Added
                    val (rRanges, aRanges) = computeInlineDiffRanges(r.text, a.text)
                    rawLines[remStart + p] = r.copy(ranges = rRanges)
                    rawLines[addStart + p] = a.copy(ranges = aRanges)
                }
            } else {
                idx++
            }
        }
    }

    fun flush() {
        val path = curPath
        if (path != null && lines.isNotEmpty()) {
            applyInlineHighlights(lines)
            files += DiffFile(path, isNew, isDeleted, added, removed, lines.toList())
        }
        curPath = null
        isNew = false
        isDeleted = false
        added = 0
        removed = 0
        lines = mutableListOf()
        inHunk = false
    }

    for (raw in diff.lineSequence()) {
        val isOldHeader =
            raw.startsWith("--- a/") || raw.trim() == "--- /dev/null" || (!inHunk && raw.startsWith("--- "))
        val isNewHeader =
            raw.startsWith("+++ b/") || raw.trim() == "+++ /dev/null" || (!inHunk && raw.startsWith("+++ "))
        when {
            isOldHeader -> {
                if (curPath != null) flush()
                val p = raw.removePrefix("--- ").trim()
                isNew = p == "/dev/null"
                if (!isNew) curPath = p.removePrefix("a/")
                inHunk = false
            }
            isNewHeader -> {
                val p = raw.removePrefix("+++ ").trim()
                isDeleted = p == "/dev/null"
                if (!isDeleted) curPath = p.removePrefix("b/")
                inHunk = false
            }
            raw.startsWith("@@") -> {
                val m = hunkRegex.find(raw)
                oldNo = m?.groupValues?.getOrNull(1)?.toIntOrNull() ?: oldNo
                newNo = m?.groupValues?.getOrNull(2)?.toIntOrNull() ?: newNo
                if (lines.isNotEmpty() && lines.last() !is DiffLine.Hunk) {
                    lines += DiffLine.Hunk(raw)
                }
                inHunk = true
            }
            inHunk && raw.startsWith("+") -> {
                added++
                lines += DiffLine.Added(newNo++, raw.drop(1))
            }
            inHunk && raw.startsWith("-") -> {
                removed++
                lines += DiffLine.Removed(oldNo++, raw.drop(1))
            }
            inHunk && raw.startsWith(" ") -> {
                oldNo++
                lines += DiffLine.Context(newNo++, raw.drop(1))
            }
            inHunk && raw.startsWith("\\") -> Unit
        }
    }
    flush()
    return files
}

private fun Modifier.codexRail(color: Color): Modifier = drawBehind {
    val x = 7.dp.toPx()
    drawLine(
        color = color,
        start = Offset(x, 0f),
        end = Offset(x, size.height),
        strokeWidth = 1.dp.toPx(),
    )
}

@Composable
internal fun ToolCard(vm: Demo, turn: Turn, item: AgentAction, tap: () -> Unit) {
    val en = LocalEnglish.current
    val androidSh = item.tool == "android_sh"
    val shell = item.tool == "run_shell" || androidSh
    val edit = item.tool == "edit"
    val waiting = item.token != null
    val hasHeader = item.caption.isNotBlank()
    val parsedFiles = remember(item.diff, edit) { if (edit) parseUnifiedDiffFiles(item.diff) else emptyList() }
    val stats = remember(item.diff) { diffStats(item.diff) }

    val fallbackTitle =
        remember(item, parsedFiles, en) {
            when {
                item.tool == "delegate_execution" -> tr(en, "Делегировано исполнителю", "Delegated to Executor")
                item.tool == "escalate_to_planner" -> tr(en, "Передано планировщику", "Escalated to Planner")
                edit && parsedFiles.isNotEmpty() && parsedFiles.all { it.isNew } ->
                    tr(en, "Создан файл", "Created file")
                edit && parsedFiles.isNotEmpty() && parsedFiles.all { it.isDeleted } ->
                    tr(en, "Удалён файл", "Deleted file")
                edit -> tr(en, "Изменён файл", "Edited file")
                shell ->
                    item.details.lineSequence().firstOrNull()?.trim().orEmpty()
                        .ifBlank { tr(en, "Команда", "Command") }
                else -> inspectionLabel(item, en)
            }
        }
    // Always prioritize FlashAgent model's `header` field when provided!
    val shownCaption = remember(item.caption, en) { localizeToolCaption(item.caption, en) }
    val title =
        when {
            item.tool == "delegate_execution" && hasHeader ->
                tr(en, "Делегировано · ", "Delegated · ") + shownCaption
            item.tool == "escalate_to_planner" && hasHeader ->
                tr(en, "Эскалация · ", "Escalated · ") + shownCaption
            hasHeader -> shownCaption
            else -> fallbackTitle
        }

    val running = item.output == null && !item.declined && turn.busy
    var expanded by remember(item, vm.chat.verbose) { mutableStateOf(vm.chat.verbose) }
    val open = waiting || expanded
    val chevronAngle by animateFloatAsState(if (open) 180f else 0f, FlashMotion.ChevronSpec, label = "Chevron")

    val headerTint =
        when {
            waiting -> accent
            running -> ink.copy(0.92f)
            item.declined -> muted.copy(0.65f)
            else -> muted
        }

    Column(Modifier.fillMaxWidth()) {
        // Minimalist Codex disclosure header row (no heavy outer box!)
        Row(
            Modifier.fillMaxWidth()
                .clip(RoundedCornerShape(8.dp))
                .clickable(enabled = !waiting) {
                    tap()
                    expanded = !expanded
                }
                .padding(vertical = 5.dp, horizontal = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(7.dp),
        ) {
            if (running && !waiting) {
                CircularProgressIndicator(
                    Modifier.size(13.dp),
                    strokeWidth = 1.6.dp,
                    color = accent,
                )
            } else {
                Icon(
                    when (item.tool) {
                        "delegate_execution" -> Icons.Rounded.SubdirectoryArrowRight
                        "escalate_to_planner" -> Icons.Rounded.ArrowUpward
                        "run_shell" -> Icons.Rounded.Terminal
                        "android_sh" -> Icons.Rounded.Android
                        "edit" -> Icons.Outlined.Edit
                        "search" -> Icons.Rounded.Search
                        "git" -> Icons.Rounded.Difference
                        "web_search",
                        "web_fetch" -> Icons.Rounded.Public
                        else -> Icons.Rounded.Description
                    },
                    null,
                    Modifier.size(15.dp),
                    headerTint,
                )
            }
            Text(
                title,
                Modifier.weight(1f, fill = false),
                fontWeight = if (waiting || running) FontWeight.Medium else FontWeight.Normal,
                fontSize = 13.5.sp,
                fontFamily = if (shell && !hasHeader) FontFamily.Monospace else FontFamily.Default,
                color = headerTint,
                maxLines = if (open) Int.MAX_VALUE else 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (edit && !open && stats != (0 to 0)) {
                DiffCountInline(stats.first, stats.second)
            } else if (waiting) {
                FlashBadge(tr(en, "подтв.", "review"), accent)
            } else if (item.failed) {
                FlashBadge(tr(en, "ошибка", "error"), MaterialTheme.colorScheme.error)
            } else if (item.declined) {
                FlashBadge(tr(en, "отклонено", "declined"), muted)
            } else if (item.unchanged) {
                FlashBadge(tr(en, "без изм.", "unchanged"), muted)
            }
            if (!waiting) {
                Icon(
                    Icons.Rounded.ExpandMore,
                    tr(en, "Подробности", "Details"),
                    Modifier.size(16.dp).rotate(chevronAngle),
                    muted.copy(0.75f),
                )
            }
        }

        AnimatedVisibility(
            visible = open,
            enter = FlashMotion.BlockEnter,
            exit = FlashMotion.BlockExit,
        ) {
            Column(
                Modifier.fillMaxWidth()
                    .codexRail(edge.copy(alpha = 0.85f))
                    .padding(start = 18.dp, top = 4.dp, bottom = 6.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (edit && parsedFiles.isNotEmpty()) {
                    if (item.diff.startsWith("outside the project: ")) {
                        val extPath = item.diff.lineSequence().firstOrNull().orEmpty().removePrefix("outside the project: ")
                        Text(
                            tr(en, "Вне проекта · ", "Outside project · ") + extPath,
                            color = warn,
                            fontSize = 11.5.sp,
                            fontFamily = FontFamily.Monospace,
                        )
                    }
                    parsedFiles.forEach { file ->
                        CodexDiffCard(file)
                    }
                } else if (edit && item.diff.isNotBlank()) {
                    ToolText(item.diff, diff = true)
                } else {
                    if (shell) {
                        val envLabel =
                            when {
                                androidSh && LocalAdbManager.isConnectedNow() -> "android_sh · ADB (uid=2000)"
                                androidSh -> "android_sh · /system/bin/sh"
                                vm.sandboxInstalled -> "${vm.activeDistroName} · /workspace"
                                else -> "/system/bin/sh"
                            }
                        Text(
                            envLabel,
                            fontSize = 11.sp,
                            fontFamily = FontFamily.Monospace,
                            color = muted.copy(0.8f),
                        )
                    }
                    if (!edit && item.details.isNotEmpty() && item.details.trim() != title.trim()) {
                        ToolText(if (shell) "$ ${item.details}" else item.details)
                    }
                    if (shell && item.diff.isNotBlank()) {
                        Text(
                            tr(en, "Фильтр FlashAgent · ", "FlashAgent guard · ") +
                                item.diff.removePrefix("held for review: "),
                            color = MaterialTheme.colorScheme.error,
                            fontSize = 12.sp,
                        )
                    } else if (!shell && !edit && item.diff.isNotBlank()) {
                        val note =
                            if (item.diff.startsWith("outside the project: ")) {
                                tr(en, "Вне проекта · ", "Outside project · ") +
                                    item.diff.removePrefix("outside the project: ")
                            } else {
                                item.diff
                            }
                        Text(
                            note,
                            color = muted,
                            fontSize = 12.sp,
                            fontFamily = FontFamily.Monospace,
                        )
                    }
                }

                if (waiting) {
                    var armed by remember(item.token) { mutableStateOf(false) }
                    LaunchedEffect(item.token) {
                        delay(350)
                        armed = true
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        FlashButton(
                            text = tr(en, "Отклонить", "Deny"),
                            primary = false,
                            enabled = armed,
                            modifier = Modifier.weight(1f),
                        ) {
                            tap()
                            vm.answer(turn, item, false)
                        }
                        FlashButton(
                            text =
                                when {
                                    shell -> tr(en, "Выполнить", "Run")
                                    edit -> tr(en, "Применить", "Apply")
                                    else -> tr(en, "Разрешить", "Allow")
                                },
                            primary = true,
                            enabled = armed,
                            modifier = Modifier.weight(1f),
                        ) {
                            tap()
                            vm.answer(turn, item, true)
                        }
                    }
                } else if (item.declined) {
                    Text(tr(en, "Действие отклонено", "Action declined"), fontSize = 12.sp, color = muted)
                } else if (!edit || item.failed || parsedFiles.isEmpty()) {
                    item.output?.let { out ->
                        if (out.isNotBlank()) ToolText(out)
                        else Text(tr(en, "Выполнено без вывода.", "Completed with no output."), fontSize = 12.sp, color = muted)
                    }
                }
            }
        }
    }
}

@Composable
private fun DiffCountInline(added: Int, removed: Int) {
    val addColor = if (lightMode) Color(0xff15803d) else Color(0xff4ade80)
    val remColor = if (lightMode) Color(0xffdc2626) else Color(0xfff87171)
    Row(
        horizontalArrangement = Arrangement.spacedBy(5.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            "+$added",
            fontSize = 12.sp,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Medium,
            color = addColor,
        )
        Text(
            "-$removed",
            fontSize = 12.sp,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Medium,
            color = remColor,
        )
    }
}

@Composable
private fun CodexDiffCard(file: DiffFile) {
    val en = LocalEnglish.current
    val isLight = lightMode
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    var copied by remember(file) { mutableStateOf(false) }

    val cardBg = if (isLight) Color(0xfff8f9fb) else Color(0xff16171a)
    val headerBg = if (isLight) Color(0xffeff1f5) else Color(0xff232529)
    val borderColor = if (isLight) Color(0xffdce0e8) else Color(0xff303238)
    val gutterBg = if (isLight) Color(0xfff1f3f7) else Color(0xff1b1d21)

    val addBar = if (isLight) Color(0xff16a34a) else Color(0xff34d399)
    val addBg = if (isLight) Color(0xffeaf7ef) else Color(0xff13281d)
    val addInlineBg = if (isLight) Color(0xffbce8cc) else Color(0xff1f4f35)
    val addNum = if (isLight) Color(0xff15803d) else Color(0xff4ade80)

    val remBar = if (isLight) Color(0xffdc2626) else Color(0xffef4444)
    val remBg = if (isLight) Color(0xfffdecec) else Color(0xff2b1619)
    val remInlineBg = if (isLight) Color(0xfff8bcbc) else Color(0xff5b2329)
    val remNum = if (isLight) Color(0xffdc2626) else Color(0xfff87171)

    val shape = RoundedCornerShape(10.dp)
    val copyPayload = remember(file) {
        file.lines.joinToString("\n") { line ->
            when (line) {
                is DiffLine.Added -> line.text
                is DiffLine.Context -> line.text
                is DiffLine.Removed -> "- ${line.text}"
                is DiffLine.Hunk -> line.text
            }
        }
    }

    Column(
        Modifier.fillMaxWidth()
            .clip(shape)
            .background(cardBg)
            .border(1.dp, borderColor, shape)
    ) {
        // Header: filename +N -M       [copy]
        Row(
            Modifier.fillMaxWidth()
                .background(headerBg)
                .padding(start = 11.dp, end = 6.dp, top = 7.dp, bottom = 7.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                file.path.substringAfterLast('/'),
                Modifier.weight(1f, fill = false),
                fontSize = 12.5.sp,
                fontFamily = FontFamily.Monospace,
                color = ink.copy(0.88f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            DiffCountInline(file.added, file.removed)
            Spacer(Modifier.weight(1f))
            Box(
                Modifier.size(26.dp)
                    .clip(RoundedCornerShape(6.dp))
                    .clickable {
                        scope.launch {
                            clipboard.setClipEntry(ClipData.newPlainText(file.path, copyPayload).toClipEntry())
                            copied = true
                            delay(1100)
                            copied = false
                        }
                    },
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    if (copied) Icons.Rounded.Check else Icons.Rounded.ContentCopy,
                    if (copied) tr(en, "Скопировано", "Copied") else tr(en, "Копировать", "Copy"),
                    Modifier.size(14.dp),
                    if (copied) addBar else muted.copy(0.8f),
                )
            }
        }

        HorizontalDivider(thickness = 0.8.dp, color = borderColor)

        val hScroll = rememberScrollState()
        SelectionContainer {
            Column(
                Modifier.horizontalFadeMask(
                        leftFade = 14.dp,
                        rightFade = 24.dp,
                        showLeft = hScroll.canScrollBackward,
                        showRight = hScroll.canScrollForward,
                    )
                    .horizontalScroll(hScroll)
                    .width(IntrinsicSize.Max)
            ) {
                file.lines.forEach { line ->
                    when (line) {
                        is DiffLine.Hunk -> {
                            Row(
                                Modifier.fillMaxWidth()
                                    .background(headerBg.copy(0.65f))
                                    .padding(horizontal = 10.dp, vertical = 3.dp)
                            ) {
                                Text(
                                    line.text,
                                    fontSize = 11.sp,
                                    fontFamily = FontFamily.Monospace,
                                    color = muted.copy(0.75f),
                                )
                            }
                        }
                        is DiffLine.Context -> {
                            DiffCodeRow(
                                lineNo = line.lineNo.toString(),
                                text = AnnotatedString(line.text),
                                barColor = Color.Transparent,
                                rowBg = Color.Transparent,
                                gutterBg = gutterBg,
                                dividerColor = borderColor,
                                numColor = muted.copy(0.7f),
                            )
                        }
                        is DiffLine.Added -> {
                            val styled =
                                remember(line.text, line.ranges, addInlineBg) {
                                    buildInlineAnnotated(line.text, line.ranges, addInlineBg)
                                }
                            DiffCodeRow(
                                lineNo = line.lineNo.toString(),
                                text = styled,
                                barColor = addBar,
                                rowBg = addBg,
                                gutterBg = addBg,
                                dividerColor = borderColor.copy(0.6f),
                                numColor = addNum,
                            )
                        }
                        is DiffLine.Removed -> {
                            val styled =
                                remember(line.text, line.ranges, remInlineBg) {
                                    buildInlineAnnotated(line.text, line.ranges, remInlineBg)
                                }
                            DiffCodeRow(
                                lineNo = line.lineNo.toString(),
                                text = styled,
                                barColor = remBar,
                                rowBg = remBg,
                                gutterBg = remBg,
                                dividerColor = borderColor.copy(0.6f),
                                numColor = remNum,
                            )
                        }
                    }
                }
            }
        }
    }
}

private fun buildInlineAnnotated(
    text: String,
    ranges: List<IntRange>,
    highlightBg: Color,
): AnnotatedString {
    if (ranges.isEmpty() || text.isEmpty()) return AnnotatedString(text)
    return buildAnnotatedString {
        append(text)
        ranges.forEach { range ->
            val start = range.first.coerceIn(0, text.length)
            val end = (range.last + 1).coerceIn(start, text.length)
            if (end > start) {
                addStyle(SpanStyle(background = highlightBg), start, end)
            }
        }
    }
}

@Composable
private fun DiffCodeRow(
    lineNo: String,
    text: AnnotatedString,
    barColor: Color,
    rowBg: Color,
    gutterBg: Color,
    dividerColor: Color,
    numColor: Color,
) {
    Row(
        Modifier.fillMaxWidth()
            .defaultMinSize(minWidth = 340.dp)
            .background(rowBg)
            .height(IntrinsicSize.Min),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.width(3.dp).fillMaxHeight().background(barColor))
        Box(
            Modifier.width(34.dp)
                .fillMaxHeight()
                .background(gutterBg)
                .padding(end = 7.dp, top = 2.dp, bottom = 2.dp),
            contentAlignment = Alignment.CenterEnd,
        ) {
            Text(
                lineNo,
                fontSize = 11.5.sp,
                fontFamily = FontFamily.Monospace,
                color = numColor,
                textAlign = TextAlign.End,
            )
        }
        Box(Modifier.width(0.8.dp).fillMaxHeight().background(dividerColor))
        Text(
            text = text,
            modifier = Modifier.padding(start = 10.dp, end = 14.dp, top = 2.dp, bottom = 2.dp),
            fontSize = 12.sp,
            lineHeight = 18.sp,
            fontFamily = FontFamily.Monospace,
            color = ink.copy(0.92f),
            softWrap = false,
        )
    }
}

@Composable
private fun ToolText(value: String, diff: Boolean = false) {
    val en = LocalEnglish.current
    val add = mint
    val remove = MaterialTheme.colorScheme.error
    val info = accent
    val annotated =
        remember(value, diff, add, remove, info) {
            if (!diff) AnnotatedString(value)
            else
                buildAnnotatedString {
                    value.lineSequence().forEachIndexed { i, line ->
                        if (i > 0) append('\n')
                        val color =
                            when {
                                line.startsWith("@@") ||
                                    line.startsWith("+++") ||
                                    line.startsWith("---") -> info
                                line.startsWith("+") -> add
                                line.startsWith("-") -> remove
                                else -> Color.Unspecified
                            }
                        withStyle(SpanStyle(color = color)) { append(line) }
                    }
                }
        }
    var showFull by remember(value) { mutableStateOf(false) }
    val scroll = rememberScrollState()
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    var copied by remember(value) { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Box(
            Modifier.fillMaxWidth()
                .then(if (showFull) Modifier.heightIn(max = 520.dp) else Modifier.heightIn(max = 200.dp))
                .clip(RoundedCornerShape(10.dp))
                .background(if (lightMode) Color(0xfff5f6f9) else Color(0xff16161a))
        ) {
            Box(
                Modifier.fillMaxWidth()
                    .verticalFadeMask(
                        topFade = 16.dp,
                        bottomFade = 24.dp,
                        showTop = scroll.canScrollBackward,
                        showBottom = scroll.canScrollForward,
                    )
                    .verticalScroll(scroll)
                    .padding(start = 11.dp, top = 10.dp, end = 38.dp, bottom = 10.dp)
            ) {
                SelectionContainer {
                    Text(annotated, fontSize = 12.sp, lineHeight = 17.sp, fontFamily = FontFamily.Monospace)
                }
            }
            IconButton(
                {
                    scope.launch {
                        clipboard.setClipEntry(ClipData.newPlainText("ToolOutput", value).toClipEntry())
                        copied = true
                        delay(1200)
                        copied = false
                    }
                },
                Modifier.align(Alignment.TopEnd).padding(2.dp).size(30.dp),
            ) {
                AnimatedContent(copied, label = "CopyTool") { ok ->
                    Icon(
                        if (ok) Icons.Rounded.Check else Icons.Rounded.ContentCopy,
                        if (ok) tr(en, "Скопировано", "Copied") else tr(en, "Копировать", "Copy"),
                        Modifier.size(14.dp),
                        tint = if (ok) mint else muted.copy(0.75f),
                    )
                }
            }
        }
        if (scroll.canScrollForward || showFull) {
            Text(
                if (showFull) tr(en, "Свернуть вывод", "Collapse output")
                else tr(en, "Показать полностью", "Show full output"),
                Modifier.clip(RoundedCornerShape(6.dp))
                    .clickable { showFull = !showFull }
                    .padding(horizontal = 4.dp, vertical = 2.dp),
                fontSize = 11.5.sp,
                color = muted,
            )
        }
    }
}

internal fun diffStats(diff: String): Pair<Int, Int> {
    var add = 0
    var remove = 0
    var inHunk = false
    for (line in diff.lineSequence()) when {
        line.startsWith("@@") -> inHunk = true
        line.startsWith("--- a/") || line == "--- /dev/null" -> inHunk = false
        inHunk && line.startsWith("+") -> add++
        inHunk && line.startsWith("-") -> remove++
    }
    return add to remove
}

internal fun localizeToolCaption(raw: String, en: Boolean): String {
    if (en || raw.isBlank()) return raw
    val t = raw.trim()
    val rules =
        listOf(
            "Read " to "Чтение · ",
            "Reading " to "Чтение · ",
            "Edited " to "Правка · ",
            "Edit " to "Правка · ",
            "Created " to "Создан · ",
            "Writing " to "Запись · ",
            "Deleted " to "Удалён · ",
            "Searched " to "Поиск · ",
            "Search " to "Поиск · ",
            "Checking " to "Проверка · ",
            "Inspecting " to "Осмотр · ",
            "Listed " to "Список · ",
            "List " to "Список · ",
            "Explored " to "Изучено · ",
            "Web search " to "Поиск в сети · ",
            "Fetched " to "Страница · ",
            "Running " to "Команда · ",
            "Run " to "Команда · ",
            "Ran " to "Команда · ",
        )
    for ((prefix, ruPrefix) in rules) {
        if (t.startsWith(prefix)) {
            return ruPrefix + t.removePrefix(prefix).trimStart()
        }
    }
    return raw
}

private fun inspectionLabel(item: AgentAction, en: Boolean): String {
    val args = runCatching { org.json.JSONObject(item.details) }.getOrNull()
    val path = args?.optString("path").orEmpty()
    return when (item.tool) {
        "git" ->
            listOf("git", args?.optString("action").orEmpty(), path)
                .filter { it.isNotBlank() }
                .joinToString(" ")
        "search" ->
            tr(en, "Поиск · ", "Search · ") +
                (args?.optString("pattern").orEmpty().ifBlank { path }).ifBlank { tr(en, "по проекту", "project") }
        "web_search" ->
            tr(en, "Поиск в сети · ", "Web search · ") + args?.optString("query").orEmpty().ifBlank { tr(en, "запрос", "query") }
        "web_fetch" ->
            tr(en, "Страница · ", "Fetched · ") + args?.optString("url").orEmpty().ifBlank { "URL" }
        else -> tr(en, "Чтение · ", "Read · ") + path.ifBlank { tr(en, "файл", "file") }
    }
}

@Composable
internal fun InspectionGroup(vm: Demo, turn: Turn, group: Inspections, tap: () -> Unit) {
    val en = LocalEnglish.current
    val items = group.items
    val last = items.last()
    if (items.size == 1) {
        ToolCard(vm, turn, last, tap)
        return
    }
    var expanded by remember(group, vm.chat.verbose) { mutableStateOf(vm.chat.verbose) }
    val working = turn.busy && last.output == null && !last.declined
    val errors = items.count { it.failed }
    val label =
        if (working)
            remember(last, last.caption, en) {
                localizeToolCaption(last.caption, en).ifBlank { inspectionLabel(last, en) }
            }
        else tr(en, "Выполнено действий · ${items.size}", "Ran ${items.size} actions")
    val chevronAngle by animateFloatAsState(if (expanded) 180f else 0f, FlashMotion.ChevronSpec, label = "GroupChevron")

    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.fillMaxWidth()
                .clip(RoundedCornerShape(8.dp))
                .clickable {
                    tap()
                    expanded = !expanded
                }
                .padding(vertical = 5.dp, horizontal = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(7.dp),
        ) {
            if (working) {
                CircularProgressIndicator(Modifier.size(13.dp), strokeWidth = 1.6.dp, color = accent)
            } else {
                Icon(
                    Icons.Rounded.Description,
                    null,
                    Modifier.size(15.dp),
                    muted,
                )
            }
            Text(
                label,
                Modifier.weight(1f, fill = false),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                color = muted,
                fontSize = 13.5.sp,
                fontWeight = FontWeight.Normal,
            )
            if (!working && errors > 0) {
                FlashBadge(
                    tr(en, "$errors ош.", "$errors err"),
                    muted,
                )
            }
            Icon(
                Icons.Rounded.ExpandMore,
                tr(en, "Показать действия", "Show actions"),
                Modifier.size(16.dp).rotate(chevronAngle),
                muted.copy(0.75f),
            )
        }
        AnimatedVisibility(
            visible = expanded,
            enter = FlashMotion.BlockEnter,
            exit = FlashMotion.BlockExit,
        ) {
            Column(
                Modifier.fillMaxWidth()
                    .codexRail(edge.copy(alpha = 0.85f))
                    .padding(start = 18.dp, top = 2.dp, bottom = 4.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                items.forEach { item -> key(item) { ToolCard(vm, turn, item, tap) } }
            }
        }
    }
}
