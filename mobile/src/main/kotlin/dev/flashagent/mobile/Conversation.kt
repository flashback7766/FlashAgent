package dev.flashagent.mobile

import android.content.ClipData
import android.widget.Toast
import androidx.compose.animation.*
import androidx.compose.animation.core.tween
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.CallSplit
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.toClipEntry
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.*
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun Conversation(
    vm: Demo,
    send: (String) -> Unit,
    tap: () -> Unit,
    topInset: Dp = 0.dp,
    bottomInset: Dp = 0.dp,
) {
    val en = LocalEnglish.current
    val messageInset = 16.dp
    val chat = vm.chat
    val context = LocalContext.current
    val state = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val bottom by remember { derivedStateOf { !state.canScrollForward } }
    val last = chat.turns.lastOrNull()
    val turnIds = remember(chat.turns.size, last?.id) { chat.turns.map { it.id }.toSet() }
    val orphans = chat.compactions.filter { it.afterTurnId !in turnIds }
    val bottomItemIndex = chat.turns.size + if (orphans.isNotEmpty()) 1 else 0
    val focusManager = LocalFocusManager.current
    var following by remember { mutableStateOf(true) }
    val scrollIntent = remember {
        object : NestedScrollConnection {
            override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                if (source == NestedScrollSource.UserInput) {
                    if (available.y > 4f) {
                        // User intentionally dragged upward to inspect history — immediately freeze autoscroll.
                        following = false
                    }
                    if (kotlin.math.abs(available.y) > 8f) {
                        focusManager.clearFocus()
                    }
                }
                return Offset.Zero
            }
        }
    }
    val searchHits =
        remember(chat, vm.searchOpen, vm.searchQuery, chat.turns.size) {
            val q = vm.searchQuery.trim()
            if (!vm.searchOpen || q.isEmpty()) emptyList()
            else
                chat.turns.indices.filter { idx ->
                    val t = chat.turns[idx]
                    t.prompt.contains(q, true) ||
                        t.text.contains(q, true) ||
                        t.actions.any { it.caption.contains(q, true) || it.details.contains(q, true) }
                }
        }
    var hitCursor by remember(chat, vm.searchQuery, searchHits) { mutableIntStateOf(0) }
    LaunchedEffect(searchHits, hitCursor) {
        val target = searchHits.getOrNull(hitCursor) ?: return@LaunchedEffect
        following = false
        state.animateScrollToItem(target)
    }
    LaunchedEffect(state) {
        snapshotFlow { state.isScrollInProgress to bottom }
            .collect { (scrolling, end) ->
                if (end) following = true
                else if (scrolling) following = false
            }
    }
    LaunchedEffect(last?.id) {
        following = true
        if (last != null && state.canScrollForward) {
            runCatching { state.animateScrollToItem(bottomItemIndex) }
        }
    }
    LaunchedEffect(last, state, vm.compacting, bottomItemIndex) {
        if (last == null && !vm.compacting) return@LaunchedEffect
        snapshotFlow { following && !bottom && !state.isScrollInProgress }
            .collect { behind ->
                if (behind) {
                    delay(48L)
                    if (following && state.canScrollForward && !state.isScrollInProgress) {
                        state.scrollToItem(bottomItemIndex)
                    }
                }
            }
    }
    val saveCode: (String, String) -> Unit = { code, lang ->
        val ext =
            when (lang.trim().lowercase()) {
                "kt", "kotlin" -> "kt"
                "rs", "rust" -> "rs"
                "py", "python" -> "py"
                "js", "javascript" -> "js"
                "ts", "typescript" -> "ts"
                "sh", "bash", "zsh", "shell" -> "sh"
                "json" -> "json"
                "yaml", "yml" -> "yml"
                "toml" -> "toml"
                "html" -> "html"
                "css" -> "css"
                "sql" -> "sql"
                "md", "markdown" -> "md"
                else -> "txt"
            }
        scope.launch {
            val savedName =
                withContext(Dispatchers.IO) {
                    runCatching {
                        val path = chat.project.path.ifBlank { vm.workspacePath }
                        val root =
                            if (path.isNotBlank()) File(path)
                            else File(context.filesDir, "workspaces/default")
                        root.mkdirs()
                        importCopy(root, "snippet.$ext", code)
                    }.getOrNull()
                }
            if (savedName != null) {
                vm.logNotice(tr(en, "Код сохранён", "Code saved"), savedName)
                Toast.makeText(context, tr(en, "Сохранено · $savedName", "Saved · $savedName"), Toast.LENGTH_SHORT).show()
            } else {
                Toast.makeText(context, tr(en, "Не удалось сохранить код", "Failed to save code"), Toast.LENGTH_SHORT).show()
            }
        }
    }
    Column(Modifier.fillMaxSize()) {
        AnimatedVisibility(vm.searchOpen) {
            Row(
                Modifier.fillMaxWidth()
                    .padding(top = topInset)
                    .background(panel)
                    .padding(horizontal = 14.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                FlashField(
                    value = vm.searchQuery,
                    onValueChange = { vm.searchQuery = it },
                    placeholder = tr(en, "Поиск по чату…", "Search chat…"),
                    leadingIcon = Icons.Rounded.Search,
                    modifier = Modifier.weight(1f),
                )
                if (vm.searchQuery.isNotBlank()) {
                    Text(
                        if (searchHits.isEmpty()) "0" else "${hitCursor + 1}/${searchHits.size}",
                        fontSize = 11.5.sp,
                        fontFamily = FontFamily.Monospace,
                        color = muted,
                    )
                    IconButton(
                        { if (searchHits.isNotEmpty()) hitCursor = (hitCursor - 1 + searchHits.size) % searchHits.size },
                        Modifier.size(30.dp),
                        enabled = searchHits.isNotEmpty(),
                    ) {
                        Icon(Icons.Rounded.KeyboardArrowUp, tr(en, "Предыдущее", "Previous"), Modifier.size(18.dp), muted)
                    }
                    IconButton(
                        { if (searchHits.isNotEmpty()) hitCursor = (hitCursor + 1) % searchHits.size },
                        Modifier.size(30.dp),
                        enabled = searchHits.isNotEmpty(),
                    ) {
                        Icon(Icons.Rounded.KeyboardArrowDown, tr(en, "Следующее", "Next"), Modifier.size(18.dp), muted)
                    }
                }
                IconButton(
                    {
                        vm.searchOpen = false
                        vm.searchQuery = ""
                    },
                    Modifier.size(30.dp),
                ) {
                    Icon(Icons.Rounded.Close, tr(en, "Закрыть поиск", "Close search"), Modifier.size(17.dp), muted)
                }
            }
        }
        Box(Modifier.weight(1f).fillMaxWidth()) {
        LazyColumn(
            Modifier.fillMaxSize()
                .nestedScroll(scrollIntent)
                .verticalFadeMask(
                    topFade = topInset + 30.dp,
                    bottomFade = bottomInset + 36.dp,
                    showTop = state.canScrollBackward,
                    showBottom = state.canScrollForward,
                ),
            state = state,
            contentPadding =
                PaddingValues(
                    start = 18.dp,
                    end = 18.dp,
                    top = (if (vm.searchOpen) 12.dp else topInset + 14.dp),
                    bottom = bottomInset + 22.dp,
                ),
            verticalArrangement = Arrangement.spacedBy(24.dp),
        ) {
            items(chat.turns, key = { it.id }) { turn ->
                Column(
                    Modifier.fillMaxWidth().animateItem(),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    // User message: restrained Obsidian graphite surface with 1px hairline border + tap actions
                    // Continuation turns render as a sleek Compaction-style hairline divider instead of dumping the internal resume prompt!
                    var showPromptActions by remember(turn) { mutableStateOf(false) }
                    if (turn.isContinuation) {
                        var showResumeContext by remember(turn) { mutableStateOf(false) }
                        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Row(
                                Modifier.fillMaxWidth()
                                    .clip(RoundedCornerShape(8.dp))
                                    .clickable {
                                        tap()
                                        showResumeContext = !showResumeContext
                                    }
                                    .padding(vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                HorizontalDivider(Modifier.weight(1f), thickness = 0.7.dp, color = edge)
                                Text(
                                    tr(en, "Продолжение задачи", "Resumed task"),
                                    fontSize = 11.5.sp,
                                    fontFamily = FontFamily.Monospace,
                                    color = muted,
                                )
                                HorizontalDivider(Modifier.weight(1f), thickness = 0.7.dp, color = edge)
                            }
                            AnimatedVisibility(
                                visible = showResumeContext,
                                enter = FlashMotion.BlockEnter,
                                exit = FlashMotion.BlockExit,
                            ) {
                                Text(
                                    turn.prompt,
                                    Modifier.fillMaxWidth()
                                        .clip(RoundedCornerShape(10.dp))
                                        .background(panel)
                                        .border(0.8.dp, edge, RoundedCornerShape(10.dp))
                                        .padding(10.dp),
                                    fontSize = 12.sp,
                                    lineHeight = 17.sp,
                                    color = muted,
                                )
                            }
                        }
                    } else Column(
                        Modifier.align(Alignment.End).fillMaxWidth(.88f),
                        horizontalAlignment = Alignment.End,
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        turn.image?.let { uri ->
                            Thumbnail(uri, Modifier.padding(end = 2.dp))
                        }
                        turn.file?.let { FlashBadge(it, accent) }
                        if (turn.prompt.isNotBlank()) {
                            val bubbleShape = RoundedCornerShape(20.dp)
                            Box(
                                Modifier.clip(bubbleShape)
                                    .background(if (lightMode) elevated else elevated)
                                    .then(
                                        if (showPromptActions) Modifier.border(0.8.dp, accent.copy(0.4f), bubbleShape)
                                        else Modifier
                                    )
                                    .clickable {
                                        tap()
                                        showPromptActions = !showPromptActions
                                    }
                                    .padding(horizontal = messageInset, vertical = 11.dp)
                            ) {
                                SelectionContainer {
                                    Text(
                                        turn.prompt,
                                        fontSize = 15.5.sp,
                                        lineHeight = 22.sp,
                                        color = ink,
                                    )
                                }
                            }
                            AnimatedVisibility(showPromptActions && !turn.busy) {
                                val clipboard = LocalClipboard.current
                                var copiedPrompt by remember(turn) { mutableStateOf(false) }
                                Row(
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    FlashPill(
                                        label = if (copiedPrompt) tr(en, "Скопировано", "Copied") else tr(en, "Копировать", "Copy"),
                                        icon = if (copiedPrompt) Icons.Rounded.Check else Icons.Rounded.ContentCopy,
                                        iconTint = if (copiedPrompt) mint else muted,
                                    ) {
                                        tap()
                                        scope.launch {
                                            clipboard.setClipEntry(
                                                ClipData.newPlainText("Prompt", turn.prompt).toClipEntry()
                                            )
                                            copiedPrompt = true
                                            delay(1100)
                                            copiedPrompt = false
                                            showPromptActions = false
                                        }
                                    }
                                    if (vm.active == null) {
                                        FlashPill(
                                            label = tr(en, "Изменить", "Edit"),
                                            icon = Icons.Rounded.Edit,
                                        ) {
                                            tap()
                                            showPromptActions = false
                                            vm.editTurn(turn)
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Chronological assistant feed: consecutive reasoning/tool work grouped into Codex "Worked for Xs >" blocks
                    val clusters = remember(turn.feed.size, turn.feed.lastOrNull()) { groupFeedClusters(turn.feed) }
                    val totalWorkClusters = remember(clusters) { clusters.count { it is FeedCluster.Work } }
                    clusters.forEachIndexed { clusterIdx, cluster ->
                        val isLastCluster = clusterIdx == clusters.lastIndex
                        when (cluster) {
                            is FeedCluster.Steer ->
                                key(cluster.part) {
                                    val dirShape = RoundedCornerShape(14.dp)
                                    Text(
                                        cluster.part.text,
                                        Modifier.align(Alignment.End)
                                            .clip(dirShape)
                                            .background(accent.copy(.12f))
                                            .border(1.dp, accent.copy(.32f), dirShape)
                                            .padding(horizontal = 13.dp, vertical = 9.dp),
                                        fontSize = 14.sp,
                                        color = ink,
                                    )
                                }
                            is FeedCluster.Role ->
                                key(cluster.part) {
                                    RoleHandoffDivider(cluster.part, vm)
                                }
                            is FeedCluster.Text ->
                                key(cluster.part) {
                                    ReplyText(
                                        raw = cluster.part.value,
                                        onSaveCode = saveCode,
                                        streaming = turn.busy && isLastCluster && turn.stage == Stage.Stream,
                                    )
                                }
                            is FeedCluster.Work ->
                                key(cluster.anchor) {
                                    WorkedCluster(
                                        vm = vm,
                                        turn = turn,
                                        parts = cluster.parts,
                                        totalWorkClusters = totalWorkClusters,
                                        isActive = turn.busy && isLastCluster,
                                        tap = tap,
                                    )
                                }
                        }
                    }

                    if (turn.children.isNotEmpty()) {
                        FlashPill(
                            label =
                                tr(en, "Субагенты · ", "Subagents · ") +
                                    turn.children.values.joinToString {
                                        it.role +
                                            " " +
                                            if (it.state == "running" && turn.busy) "…"
                                            else if (it.state == "done") "✓" else "×"
                                    },
                            selected = true,
                            icon = Icons.Rounded.SmartToy,
                        ) {
                            vm.agentTurn = turn
                            vm.panel = Panel.Agents
                        }
                    }

                    if (turn.stage == Stage.Search && clusters.lastOrNull() !is FeedCluster.Work) {
                        ActivityLine(
                            vm,
                            turn.progress + if (turn.step > 1) tr(en, " · шаг ${turn.step}", " · step ${turn.step}") else "",
                        )
                    }

                    turn.queued?.let {
                        Text(tr(en, "В очереди · $it", "Queued · $it"), color = muted, fontSize = 12.5.sp)
                    }

                    turn.failure?.let { msg ->
                        FlashCard(
                            radius = FlashRadius.Card,
                            backgroundColor = MaterialTheme.colorScheme.error.copy(0.08f),
                        ) {
                            Column(
                                Modifier.fillMaxWidth().padding(14.dp),
                                verticalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                Text(
                                    msg,
                                    color = MaterialTheme.colorScheme.error,
                                    fontSize = 13.5.sp,
                                    lineHeight = 19.sp,
                                )
                                val looksLikeConfigIssue =
                                    msg.contains("ключ", ignoreCase = true) ||
                                        msg.contains("key", ignoreCase = true) ||
                                        msg.contains("HTTP 401") ||
                                        msg.contains("HTTP 403") ||
                                        msg.contains("HTTP 404") ||
                                        msg.contains("провайдер", ignoreCase = true) ||
                                        msg.contains("provider", ignoreCase = true) ||
                                        msg.contains("адрес API", ignoreCase = true) ||
                                        msg.contains("api", ignoreCase = true) ||
                                        msg.contains("url", ignoreCase = true) ||
                                        msg.contains("сервер", ignoreCase = true) ||
                                        msg.contains("server", ignoreCase = true) ||
                                        msg.contains("auth", ignoreCase = true) ||
                                        msg.contains("token", ignoreCase = true)
                                val canRecover = turn === last && vm.active == null && turn.actions.isNotEmpty()
                                if (canRecover || (turn.canRetry && turn === last) || looksLikeConfigIssue) {
                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        if (canRecover) {
                                            FlashPill(
                                                label = tr(en, "Продолжить", "Continue"),
                                                icon = Icons.Rounded.PlayArrow,
                                                selected = true,
                                            ) {
                                                tap()
                                                vm.continueFromStopped(turn)
                                            }
                                        }
                                        if (turn.canRetry && turn === last) {
                                            FlashPill(
                                                label = tr(en, "Повторить", "Retry"),
                                                icon = Icons.Rounded.Refresh,
                                                selected = !canRecover,
                                            ) {
                                                tap()
                                                vm.retry(turn)
                                            }
                                        }
                                        if (looksLikeConfigIssue) {
                                            FlashPill(
                                                label = tr(en, "Провайдеры", "Providers"),
                                                icon = Icons.Rounded.Tune,
                                            ) {
                                                tap()
                                                vm.panel = Panel.Providers
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if (turn.stage == Stage.Stopped) {
                        if (turn === last && vm.active == null) {
                            FlashCard(
                                radius = FlashRadius.Card,
                                backgroundColor = panel,
                            ) {
                                Column(
                                    Modifier.fillMaxWidth().padding(14.dp),
                                    verticalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Text(
                                        tr(en, "Задача остановлена", "Task stopped"),
                                        fontSize = 13.sp,
                                        fontWeight = FontWeight.Medium,
                                        color = muted,
                                    )
                                    FlashButton(
                                        text = tr(en, "Продолжить с остановки", "Continue from stop"),
                                        icon = Icons.Rounded.PlayArrow,
                                        primary = true,
                                        modifier = Modifier.fillMaxWidth(),
                                    ) {
                                        tap()
                                        vm.continueFromStopped(turn)
                                    }
                                    Row(
                                        Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                                    ) {
                                        FlashButton(
                                            text = tr(en, "С последнего хода", "Retry last turn"),
                                            icon = Icons.Rounded.Refresh,
                                            primary = false,
                                            modifier = Modifier.weight(1f),
                                        ) {
                                            tap()
                                            vm.retryStoppedTurn(turn)
                                        }
                                        FlashButton(
                                            text = tr(en, "Изменить промпт", "Edit prompt"),
                                            icon = Icons.Rounded.Edit,
                                            primary = false,
                                            modifier = Modifier.weight(1f),
                                        ) {
                                            tap()
                                            vm.editTurn(turn)
                                        }
                                    }
                                }
                            }
                        } else {
                            Text(tr(en, "Остановлено", "Stopped"), color = muted, fontSize = 12.5.sp)
                        }
                    }

                    // Unified single-line footer: actions on the left, compact mono telemetry on the right
                    val showActions = !turn.busy
                    val isLastTurn = turn === last
                    val showTelemetry =
                        vm.showTokens &&
                            !turn.busy &&
                            (turn.inputTokens > 0 || turn.outputTokens > 0 || turn.actions.isNotEmpty())
                    if (showActions || showTelemetry) {
                        val clipboard = LocalClipboard.current
                        var copied by remember(turn) { mutableStateOf(false) }
                        Row(
                            Modifier.fillMaxWidth().padding(top = 2.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(2.dp),
                        ) {
                            if (showActions) {
                                if (turn.text.isNotEmpty()) {
                                    IconButton(
                                        {
                                            tap()
                                            scope.launch {
                                                clipboard.setClipEntry(
                                                    ClipData.newPlainText("FlashAgent", turn.text)
                                                        .toClipEntry()
                                                )
                                                copied = true
                                                delay(1300)
                                                copied = false
                                            }
                                        },
                                        Modifier.size(32.dp).springPress(.8f),
                                    ) {
                                        AnimatedContent(copied, label = "Copy") { ok ->
                                            Icon(
                                                if (ok) Icons.Rounded.Check
                                                else Icons.Rounded.ContentCopy,
                                                if (ok) tr(en, "Скопировано", "Copied") else tr(en, "Копировать ответ", "Copy reply"),
                                                Modifier.size(15.dp),
                                                if (ok) mint else muted,
                                            )
                                        }
                                    }
                                }
                                if (isLastTurn && turn.variants.size > 1) {
                                    val i = turn.variants.indexOf(turn).coerceAtLeast(0)
                                    IconButton(
                                        {
                                            tap()
                                            vm.selectVariant(turn, i - 1)
                                        },
                                        Modifier.size(30.dp),
                                        enabled = i > 0,
                                    ) {
                                        Icon(Icons.Rounded.ChevronLeft, tr(en, "Предыдущий", "Previous"), Modifier.size(17.dp))
                                    }
                                    Text(
                                        "${i + 1}/${turn.variants.size}",
                                        fontSize = 11.5.sp,
                                        fontFamily = FontFamily.Monospace,
                                        color = muted,
                                    )
                                    IconButton(
                                        {
                                            tap()
                                            vm.selectVariant(turn, i + 1)
                                        },
                                        Modifier.size(30.dp),
                                        enabled = i < turn.variants.lastIndex,
                                    ) {
                                        Icon(Icons.Rounded.ChevronRight, tr(en, "Следующий", "Next"), Modifier.size(17.dp))
                                    }
                                }
                                if (isLastTurn) {
                                    IconButton(
                                        {
                                            tap()
                                            vm.retry(turn)
                                        },
                                        Modifier.size(32.dp),
                                    ) {
                                        Icon(
                                            Icons.Rounded.Refresh,
                                            tr(en, "Перегенерировать", "Regenerate"),
                                            Modifier.size(16.dp),
                                            tint = muted,
                                        )
                                    }
                                }
                                if (!isLastTurn && chat.turns.size > 1) {
                                    IconButton(
                                        {
                                            tap()
                                            vm.forkFrom(turn)
                                        },
                                        Modifier.size(32.dp).springPress(.8f),
                                    ) {
                                        Icon(
                                            Icons.AutoMirrored.Rounded.CallSplit,
                                            tr(en, "Ветка от этого сообщения", "Fork from this message"),
                                            Modifier.size(15.dp),
                                            tint = muted,
                                        )
                                    }
                                }
                            }
                            Spacer(Modifier.weight(1f))
                            if (showTelemetry) {
                                val parts = buildList {
                                    val promptShown =
                                        turn.lastPromptTokens.takeIf { it > 0L } ?: turn.inputTokens
                                    if (promptShown > 0 || turn.outputTokens > 0) {
                                        add("↑${compactNum(promptShown)} ↓${compactNum(turn.outputTokens)}")
                                    }
                                    turn.tokensPerSecond?.let { add(tr(en, "$it т/с", "$it t/s")) }
                                    if (turn.durationMs >= 1000L) {
                                        val sec = turn.durationMs / 1000f
                                        add(
                                            if (en) {
                                                if (sec >= 10f) "${sec.toInt()}s" else "%.1fs".format(sec)
                                            } else {
                                                if (sec >= 10f) "${sec.toInt()}с" else "%.1fс".format(sec)
                                            }
                                        )
                                    }
                                    if (turn.actions.isNotEmpty()) {
                                        add(tr(en, "${turn.actions.size} действ.", "${turn.actions.size} actions"))
                                    }
                                }
                                if (parts.isNotEmpty()) {
                                    Text(
                                        parts.joinToString(" · "),
                                        Modifier.clip(RoundedCornerShape(6.dp))
                                            .clickable { vm.panel = Panel.Context }
                                            .padding(horizontal = 6.dp, vertical = 4.dp),
                                        color = muted.copy(0.8f),
                                        fontSize = 11.5.sp,
                                        fontFamily = FontFamily.Monospace,
                                    )
                                }
                            }
                        }
                    }
                }
                val anchored = chat.compactions.filter { it.afterTurnId == turn.id }
                if (anchored.isNotEmpty()) {
                    Column(
                        Modifier.fillMaxWidth().padding(top = 12.dp),
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        anchored.forEach { rec ->
                            key(rec) { CompactionCardView(rec, vm, tap, saveCode) }
                        }
                    }
                }
            }
            if (orphans.isNotEmpty()) {
                item {
                    Column(
                        Modifier.fillMaxWidth(),
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        orphans.forEach { rec ->
                            key(rec) { CompactionCardView(rec, vm, tap, saveCode) }
                        }
                    }
                }
            }
            item { Spacer(Modifier.height(4.dp)) }
        }
        androidx.compose.animation.AnimatedVisibility(
            visible = !bottom && !following,
            modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = bottomInset + 10.dp),
            enter = fadeIn(tween(130)) + scaleIn(initialScale = 0.85f, animationSpec = tween(130)),
            exit = fadeOut(tween(100)) + scaleOut(targetScale = 0.85f, animationSpec = tween(100)),
        ) {
            Box(
                Modifier.size(38.dp)
                    .shadow(10.dp, CircleShape, ambientColor = Color.Black.copy(0.45f), spotColor = Color.Black.copy(0.45f))
                    .clip(CircleShape)
                    .background(panel)
                    .border(0.7.dp, strongEdge.copy(0.65f), CircleShape)
                    .clickable {
                        scope.launch {
                            state.animateScrollToItem(bottomItemIndex)
                            following = true
                        }
                    },
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Rounded.ArrowDownward, tr(en, "Вниз", "Scroll to bottom"), Modifier.size(18.dp), tint = ink)
                if (vm.active != null) {
                    Box(
                        Modifier.align(Alignment.TopEnd)
                            .padding(6.dp)
                            .size(6.dp)
                            .clip(CircleShape)
                            .background(accent)
                    )
                }
            }
        }
        }
    }
}

private fun compactNum(n: Long): String =
    when {
        n >= 1_000_000L -> "%.1fM".format(n / 1_000_000f)
        n >= 10_000L -> "${n / 1000}k"
        n >= 1_000L -> "%.1fk".format(n / 1_000f)
        else -> n.toString()
    }

internal fun localizeCompactionHeadings(md: String, en: Boolean = false): String {
    if (en) {
        return md.lines().joinToString("\n") { line ->
            val trimmed = line.trim()
            if (trimmed.startsWith("## ") || trimmed.startsWith("### ")) {
                "**${trimmed.removePrefix("### ").removePrefix("## ")}**"
            } else line
        }
    }
    val map =
        listOf(
            "## Objective" to "## Цель",
            "## Requirements" to "## Требования",
            "## Decisions" to "## Решения",
            "## Work State" to "## Состояние работы",
            "### Completed" to "### Выполнено",
            "### Active" to "### В работе",
            "### Blocked" to "### Заблокировано",
            "## Next Move" to "## Следующий шаг",
            "## Relevant Files" to "## Файлы",
            "## Important Context" to "## Важный контекст",
        )
    return md.lines()
        .joinToString("\n") { line ->
            val trimmed = line.trim()
            val match = map.firstOrNull { (eng, _) -> trimmed.equals(eng, ignoreCase = true) }
            if (match != null) "**${match.second.removePrefix("## ").removePrefix("### ")}**"
            else line
        }
}

@Composable
private fun CompactionRule(label: String, tint: androidx.compose.ui.graphics.Color = muted) {
    Row(
        Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        HorizontalDivider(Modifier.weight(1f), thickness = 0.8.dp, color = edge)
        Text(
            label,
            fontSize = 11.5.sp,
            fontFamily = FontFamily.Monospace,
            color = tint,
        )
        HorizontalDivider(Modifier.weight(1f), thickness = 0.8.dp, color = edge)
    }
}

@Composable
private fun CompactionCardView(
    record: CompactionRecord,
    vm: Demo,
    tap: () -> Unit,
    saveCode: (String, String) -> Unit,
) {
    val en = LocalEnglish.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    var expanded by remember(record) { mutableStateOf(true) }
    var copied by remember(record) { mutableStateOf(false) }
    var elapsedSec by remember(record) { mutableIntStateOf(0) }
    LaunchedEffect(record, record.state) {
        if (record.state != CompactionState.Started) return@LaunchedEffect
        while (true) {
            elapsedSec =
                ((System.currentTimeMillis() - record.startedAtMs) / 1000L).toInt().coerceAtLeast(1)
            delay(500)
        }
    }

    Column(
        Modifier.fillMaxWidth().padding(vertical = 4.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        CompactionRule(tr(en, "Сжатие сессии начато", "Context compaction started"))

        when (record.state) {
            CompactionState.Started -> {
                if (record.summary.isNotBlank()) {
                    FlashCard(radius = FlashRadius.Card, backgroundColor = panel, borderColor = edge) {
                        Box(Modifier.fillMaxWidth().padding(13.dp)) {
                            ReplyText(
                                localizeCompactionHeadings(record.summary, en),
                                onSaveCode = saveCode,
                            )
                        }
                    }
                }
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    CircularProgressIndicator(
                        Modifier.size(13.dp),
                        strokeWidth = 1.6.dp,
                        color = accent,
                    )
                    Text(
                        tr(
                            en,
                            "Пишу сводку разговора… ${elapsedSec}с",
                            "Summarizing conversation… ${elapsedSec}s",
                        ),
                        fontSize = 13.sp,
                        color = muted,
                        modifier = Modifier.weight(1f),
                    )
                    if (record.focus.isNotBlank()) {
                        FlashBadge(record.focus.take(18), accent)
                    }
                }
            }
            CompactionState.Done -> {
                val chevronAngle by
                    androidx.compose.animation.core.animateFloatAsState(
                        if (expanded) 180f else 0f,
                        FlashMotion.ChevronSpec,
                        label = "CompactionChevron",
                    )
                FlashCard(radius = FlashRadius.Card, backgroundColor = panel, borderColor = edge) {
                    Column(Modifier.fillMaxWidth()) {
                        Row(
                            Modifier.fillMaxWidth()
                                .clickable {
                                    tap()
                                    expanded = !expanded
                                }
                                .padding(horizontal = 13.dp, vertical = 10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Icon(Icons.Rounded.Compress, null, Modifier.size(16.dp), tint = accent)
                            Text(
                                tr(en, "Сводка контекста", "Context summary"),
                                Modifier.weight(1f),
                                fontSize = 13.5.sp,
                                fontWeight = FontWeight.Medium,
                                color = ink,
                            )
                            if (record.focus.isNotBlank()) {
                                FlashBadge(record.focus.take(16), accent)
                            }
                            IconButton(
                                {
                                    tap()
                                    scope.launch {
                                        clipboard.setClipEntry(
                                            ClipData.newPlainText("Summary", record.summary)
                                                .toClipEntry()
                                        )
                                        copied = true
                                        delay(1200)
                                        copied = false
                                    }
                                },
                                Modifier.size(28.dp),
                            ) {
                                Icon(
                                    if (copied) Icons.Rounded.Check else Icons.Rounded.ContentCopy,
                                    tr(en, "Копировать сводку", "Copy summary"),
                                    Modifier.size(14.dp),
                                    tint = if (copied) mint else muted,
                                )
                            }
                            Icon(
                                Icons.Rounded.ExpandMore,
                                tr(en, "Свернуть или развернуть", "Expand or collapse"),
                                Modifier.size(17.dp).graphicsLayer { rotationZ = chevronAngle },
                                tint = muted,
                            )
                        }
                        AnimatedVisibility(
                            visible = expanded,
                            enter = FlashMotion.BlockEnter,
                            exit = FlashMotion.BlockExit,
                        ) {
                            Column(
                                Modifier.fillMaxWidth()
                                    .padding(start = 13.dp, end = 13.dp, bottom = 13.dp),
                                verticalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                HorizontalDivider(color = edge.copy(0.7f))
                                ReplyText(
                                    localizeCompactionHeadings(record.summary, en),
                                    onSaveCode = saveCode,
                                )
                            }
                        }
                    }
                }
                if (record.inputTokens > 0 || record.outputTokens > 0) {
                    Text(
                        tr(
                            en,
                            "стоимость сводки ${compactNum(record.inputTokens)} вход · ${compactNum(record.outputTokens)} выход",
                            "summary cost ${compactNum(record.inputTokens)} in · ${compactNum(record.outputTokens)} out",
                        ),
                        Modifier.padding(horizontal = 4.dp),
                        fontSize = 11.5.sp,
                        fontFamily = FontFamily.Monospace,
                        color = muted.copy(0.85f),
                    )
                }
                val footer =
                    if (record.windowBefore > record.windowAfter && record.windowBefore > 0) {
                        tr(
                            en,
                            "Сессия сжата · ${compactNum(record.windowBefore)} → ${compactNum(record.windowAfter)}",
                            "Session compacted · ${compactNum(record.windowBefore)} → ${compactNum(record.windowAfter)}",
                        )
                    } else {
                        tr(en, "Сессия сжата", "Session compacted")
                    }
                CompactionRule(footer, tint = mint)
            }
            CompactionState.Failed -> {
                Text(
                    record.error ?: tr(en, "Не удалось сжать сессию", "Failed to compact session"),
                    Modifier.padding(horizontal = 4.dp),
                    fontSize = 13.sp,
                    color = MaterialTheme.colorScheme.error,
                )
                if (vm.active == null && !vm.compacting) {
                    Row(Modifier.padding(horizontal = 4.dp)) {
                        FlashPill(
                            label = tr(en, "Повторить", "Retry"),
                            icon = Icons.Rounded.Refresh,
                            selected = true,
                        ) {
                            tap()
                            vm.compactContext(record.focus)
                        }
                    }
                }
                CompactionRule(tr(en, "Не удалось сжать сессию", "Failed to compact session"), tint = MaterialTheme.colorScheme.error)
            }
        }
    }
}

internal sealed class FeedCluster {
    data class Work(val parts: List<FeedPart>, val anchor: FeedPart) : FeedCluster()
    data class Text(val part: Passage) : FeedCluster()
    data class Steer(val part: Direction) : FeedCluster()
    data class Role(val part: RoleTransition) : FeedCluster()
}

internal fun groupFeedClusters(feed: List<FeedPart>): List<FeedCluster> {
    if (feed.isEmpty()) return emptyList()
    val result = mutableListOf<FeedCluster>()
    var buffer = mutableListOf<FeedPart>()

    fun flushWork() {
        if (buffer.isNotEmpty()) {
            result += FeedCluster.Work(buffer.toList(), buffer.first())
            buffer = mutableListOf()
        }
    }

    for (part in feed) {
        when (part) {
            is Passage -> {
                flushWork()
                result += FeedCluster.Text(part)
            }
            is Direction -> {
                flushWork()
                result += FeedCluster.Steer(part)
            }
            is RoleTransition -> {
                flushWork()
                result += FeedCluster.Role(part)
            }
            is ReasoningBlock,
            is Inspections,
            is AgentAction -> buffer += part
        }
    }
    flushWork()
    return result
}

@Composable
private fun RoleHandoffDivider(transition: RoleTransition, vm: Demo) {
    val en = LocalEnglish.current
    val isExecutor = transition.role.equals("executor", ignoreCase = true)
    val roleLabel =
        if (isExecutor) tr(en, "Исполнитель", "Executor")
        else tr(en, "Планировщик", "Planner")
    val modelLabel =
        remember(transition.model) {
            transition.model.takeIf { it.isNotBlank() }?.let { vm.displayModelName(it) }.orEmpty()
        }
    Row(
        Modifier.fillMaxWidth().padding(vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        HorizontalDivider(Modifier.weight(1f), thickness = 0.7.dp, color = edge)
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            Text(
                roleLabel,
                fontSize = 11.5.sp,
                fontWeight = FontWeight.Medium,
                color = if (isExecutor) ink.copy(0.78f) else muted,
            )
            if (modelLabel.isNotBlank()) {
                Text(
                    "· $modelLabel",
                    fontSize = 11.sp,
                    fontFamily = FontFamily.Monospace,
                    color = muted.copy(0.75f),
                    maxLines = 1,
                )
            }
        }
        HorizontalDivider(Modifier.weight(1f), thickness = 0.7.dp, color = edge)
    }
}

internal fun formatWorkDuration(ms: Long, en: Boolean): String {
    val totalSec = (ms / 1000L).coerceAtLeast(0L)
    return when {
        totalSec < 60L -> if (en) "${totalSec}s" else "$totalSec с"
        else -> {
            val m = totalSec / 60L
            val s = totalSec % 60L
            if (en) "${m}m ${s}s" else "$m м $s с"
        }
    }
}

@Composable
private fun WorkedCluster(
    vm: Demo,
    turn: Turn,
    parts: List<FeedPart>,
    totalWorkClusters: Int,
    isActive: Boolean,
    tap: () -> Unit,
) {
    val en = LocalEnglish.current
    val hasWaitingApproval =
        parts.any { p ->
            when (p) {
                is AgentAction -> p.token != null
                is Inspections -> p.items.any { it.token != null }
                else -> false
            }
        }
    val blockStartMs =
        parts
            .flatMap { p ->
                when (p) {
                    is ReasoningBlock -> listOf(p.startedAtMs)
                    is AgentAction -> listOf(p.startedAtMs)
                    is Inspections -> listOf(p.startedAtMs) + p.items.map { it.startedAtMs }
                    else -> emptyList()
                }
            }
            .filter { it > 0L }
            .minOrNull() ?: 0L
    val blockEndMs =
        parts
            .flatMap { p ->
                when (p) {
                    is ReasoningBlock -> listOf(p.finishedAtMs)
                    is AgentAction -> listOf(p.finishedAtMs)
                    is Inspections -> listOf(p.finishedAtMs) + p.items.map { it.finishedAtMs }
                    else -> emptyList()
                }
            }
            .filter { it > 0L }
            .maxOrNull() ?: 0L
    val recordedDurationMs =
        when {
            blockStartMs > 0L && blockEndMs > blockStartMs -> blockEndMs - blockStartMs
            !isActive && blockStartMs == 0L && totalWorkClusters == 1 && turn.durationMs > 0L -> turn.durationMs
            else -> 0L
        }
    val liveStartMs =
        remember(parts.firstOrNull(), blockStartMs) {
            blockStartMs.takeIf { it > 0L } ?: System.currentTimeMillis()
        }
    var finishedMs by remember(parts.firstOrNull()) {
        mutableLongStateOf(if (isActive) 0L else recordedDurationMs)
    }
    var nowMs by remember { mutableLongStateOf(System.currentTimeMillis()) }
    var userToggled by remember(parts.firstOrNull()) { mutableStateOf<Boolean?>(null) }
    var wasActive by remember(parts.firstOrNull()) { mutableStateOf(isActive) }

    LaunchedEffect(isActive) {
        if (isActive) {
            wasActive = true
            while (true) {
                nowMs = System.currentTimeMillis()
                delay(1000L)
            }
        } else if (wasActive) {
            finishedMs =
                if (blockStartMs > 0L && blockEndMs > blockStartMs) {
                    (blockEndMs - blockStartMs).coerceAtLeast(1000L)
                } else {
                    (System.currentTimeMillis() - liveStartMs).coerceAtLeast(1000L)
                }
            wasActive = false
            // Auto-collapse when work finishes or text interrupts it
            userToggled = false
        }
    }

    val open = hasWaitingApproval || (userToggled ?: isActive)
    val chevronAngle by
        androidx.compose.animation.core.animateFloatAsState(
            if (open) 90f else 0f,
            FlashMotion.ChevronSpec,
            label = "WorkChevron",
        )
    val elapsedMs =
        when {
            isActive -> (nowMs - liveStartMs).coerceAtLeast(0L)
            recordedDurationMs > 0L -> recordedDurationMs
            finishedMs > 0L -> finishedMs
            else -> 0L
        }
    val label =
        when {
            isActive && elapsedMs >= 1000L ->
                tr(
                    en,
                    "Работаю · ${formatWorkDuration(elapsedMs, false)}",
                    "Working · ${formatWorkDuration(elapsedMs, true)}",
                )
            isActive -> tr(en, "Работаю…", "Working…")
            elapsedMs >= 1000L ->
                tr(
                    en,
                    "Работал ${formatWorkDuration(elapsedMs, false)}",
                    "Worked for ${formatWorkDuration(elapsedMs, true)}",
                )
            else -> tr(en, "Работал", "Worked")
        }

    val railColor = edge.copy(alpha = 0.85f)
    val workMood =
        when {
            hasWaitingApproval -> MascotMood.Approval
            isActive && (turn.activeRole.equals("executor", ignoreCase = true) || parts.lastOrNull() is AgentAction || parts.lastOrNull() is Inspections) ->
                MascotMood.Executing
            else -> MascotMood.Thinking
        }
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.clip(RoundedCornerShape(8.dp))
                .clickable(enabled = !hasWaitingApproval) {
                    tap()
                    userToggled = !open
                }
                .padding(vertical = 4.dp, horizontal = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            AnimatedVisibility(
                visible = isActive && vm.showMascot,
                enter = fadeIn(tween(180)) + expandHorizontally(tween(180)),
                exit = fadeOut(tween(140)) + shrinkHorizontally(tween(140)),
            ) {
                MascotMini(vm = vm, mood = workMood, width = 17.dp)
            }
            Text(
                text = label,
                fontSize = 13.5.sp,
                color = if (isActive) ink.copy(0.84f) else muted,
                fontWeight = FontWeight.Normal,
            )
            Icon(
                imageVector = Icons.Rounded.ChevronRight,
                contentDescription = tr(en, "Подробности работы", "Work details"),
                modifier = Modifier.size(16.dp).rotate(chevronAngle),
                tint = muted.copy(0.8f),
            )
        }
        AnimatedVisibility(
            visible = open,
            enter = FlashMotion.BlockEnter,
            exit = FlashMotion.BlockExit,
        ) {
            Column(
                Modifier.fillMaxWidth()
                    .drawBehind {
                        val x = 6.dp.toPx()
                        drawLine(
                            color = railColor,
                            start = Offset(x, 0f),
                            end = Offset(x, size.height),
                            strokeWidth = 1.dp.toPx(),
                        )
                    }
                    .padding(start = 16.dp, top = 4.dp, bottom = 6.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                parts.forEach { part ->
                    key(part) {
                        when (part) {
                            is ReasoningBlock ->
                                ProviderReasoning(
                                    part,
                                    isActive && turn.feed.lastOrNull() === part,
                                    tap,
                                )
                            is Inspections -> InspectionGroup(vm, turn, part, tap)
                            is AgentAction -> ToolCard(vm, turn, part, tap)
                            else -> Unit
                        }
                    }
                }
            }
        }
    }
}
