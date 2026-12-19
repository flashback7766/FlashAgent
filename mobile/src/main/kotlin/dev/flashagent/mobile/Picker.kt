package dev.flashagent.mobile

import android.content.ClipData
import android.widget.Toast
import androidx.compose.animation.*
import androidx.compose.animation.core.tween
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.toClipEntry
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

@Composable
internal fun Option(
    icon: ImageVector,
    title: String,
    info: String = "",
    selected: Boolean = false,
    action: () -> Unit,
) = FlashRow(icon = icon, title = title, info = info, selected = selected, onClick = action)

val Mode.icon: ImageVector
    get() =
        when (this) {
            Mode.Manual -> Icons.Rounded.VerifiedUser
            Mode.Plan -> Icons.Rounded.Visibility
            Mode.Auto -> Icons.Rounded.AutoFixHigh
            Mode.AcceptAll -> Icons.Rounded.FlashOn
            Mode.Yolo -> Icons.Rounded.Bolt
        }

@Composable
fun Picker(vm: Demo, tap: () -> Unit, send: (String) -> Unit = { vm.send(it) }) {
    val sheet = vm.panel ?: return
    val activityView = LocalView.current
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val reveal = remember { ThemeReveal() }
    val scope = rememberCoroutineScope()
    DisposableEffect(reveal) { onDispose { reveal.cancel() } }
    val chat = vm.chat
    val en = LocalEnglish.current

    MenuSheet(sheet.localizedTitle(en), onDismiss = { vm.panel = null }) { dismiss ->
        val close = {
            tap()
            dismiss()
        }
        val resolver = context.contentResolver
        fun retain(uri: android.net.Uri) {
            runCatching {
                resolver.takePersistableUriPermission(
                    uri,
                    android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION,
                )
            }
        }
        val picker =
            androidx.activity.compose.rememberLauncherForActivityResult(
                androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia()
            ) { uri ->
                if (uri != null) {
                    retain(uri)
                    chat.image = uri.toString()
                    dismiss()
                }
            }
        val document =
            androidx.activity.compose.rememberLauncherForActivityResult(
                androidx.activity.result.contract.ActivityResultContracts.OpenDocument()
            ) { uri ->
                if (uri != null) {
                    retain(uri)
                    chat.document = uri.toString()
                    chat.attachment =
                        runCatching {
                                resolver
                                    .query(
                                        uri,
                                        arrayOf(android.provider.OpenableColumns.DISPLAY_NAME),
                                        null,
                                        null,
                                        null,
                                    )
                                    ?.use { if (it.moveToFirst()) it.getString(0) else null }
                            }
                            .getOrNull() ?: tr(en, "Файл", "File")
                    dismiss()
                }
            }

        val scrollState = rememberScrollState()
        LaunchedEffect(sheet) { scrollState.scrollTo(0) }
        Column(Modifier.fillMaxWidth()) {
            // Sticky sheet header stays anchored while body scrolls cleanly through the fade mask beneath it
            Row(
                Modifier.fillMaxWidth().padding(start = 24.dp, end = 18.dp, bottom = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(Modifier.weight(1f)) {
                    Swap(sheet.localizedTitle(en)) {
                        Text(
                            it,
                            fontSize = 19.sp,
                            fontWeight = FontWeight.SemiBold,
                            letterSpacing = (-0.4).sp,
                            color = ink,
                        )
                    }
                }
                IconButton(
                    onClick = close,
                    modifier = Modifier.size(34.dp),
                ) {
                    Icon(Icons.Rounded.Close, tr(en, "Закрыть", "Close"), Modifier.size(19.dp), muted)
                }
            }
            if (scrollState.canScrollBackward) {
                FlashDivider()
            }
            Column(
                Modifier.fillMaxWidth()
                    .verticalFadeMask(
                        topFade = 22.dp,
                        bottomFade = 28.dp,
                        showTop = scrollState.canScrollBackward,
                        showBottom = scrollState.canScrollForward,
                    )
                    .verticalScroll(scrollState)
                    .padding(start = 18.dp, end = 18.dp, top = 4.dp, bottom = 14.dp)
            ) {
            AnimatedContent(
                sheet,
                transitionSpec = { fadeIn(tween(150)) togetherWith fadeOut(tween(110)) },
                label = "SheetBody",
            ) { page ->
                Column(Modifier.fillMaxWidth()) {
                    when (page) {
                        Panel.Models -> ModelPickerSheet(vm, close)
                        Panel.Providers -> ProvidersSheet(vm, close)
                        Panel.Sandbox -> SandboxSheet(vm)
                        Panel.Adb -> AdbSheet(vm)
                        Panel.Terminal -> TerminalSheet(vm, close)
                        Panel.Projects -> ProjectsSheet(vm, close)
                        Panel.Workspace -> PhoneFiles(chat, close)
                        Panel.Settings -> SettingsSheet(vm, activityView, reveal, close)

                        Panel.Help -> {
                            vm.commands.forEach { cmd ->
                                val meta = commandMeta(cmd, en)
                                Option(meta.icon, cmd, meta.description) {
                                    chat.draft = cmd
                                    dismiss()
                                }
                            }
                        }

                        Panel.Effort -> {
                            LaunchedEffect(vm.activeConnection?.model, vm.activeConnection?.url) {
                                vm.refreshEfforts()
                            }
                            vm.efforts.forEach { level ->
                                val desc =
                                    when (level.lowercase()) {
                                        "auto" -> tr(en, "Автоматически подбирать глубину под задачу", "Automatically match reasoning depth to the task")
                                        "off",
                                        "none",
                                        "disabled" -> tr(en, "Отключить внутренние рассуждения", "Disable internal reasoning")
                                        "low",
                                        "minimal",
                                        "min" -> tr(en, "Быстрый ответ, минимальные рассуждения", "Fast answer with light reasoning")
                                        "medium",
                                        "mid" -> tr(en, "Баланс скорости и глубины", "Balanced speed and depth")
                                        "high" -> tr(en, "Глубокие рассуждения для сложных задач", "Deep reasoning for complex tasks")
                                        "xhigh",
                                        "max" -> tr(en, "Максимальная глубина рассуждений", "Maximum reasoning depth")
                                        else -> ""
                                    }
                                Option(
                                    Icons.Rounded.Psychology,
                                    formatEffortLabel(level),
                                    desc,
                                    selected = chat.effort.equals(level, ignoreCase = true),
                                ) {
                                    chat.effort = level
                                    vm.patchConfig { put("effort", level) }
                                    close()
                                }
                            }
                        }

                        Panel.Usage -> UsageSheet(vm)
                        Panel.Goal -> GoalSheet(vm, close)
                        Panel.Skills -> SkillsSheet(vm, close)
                        Panel.Mcp -> McpSheet(vm)
                        Panel.Notices -> NoticesSheet(vm)
                        Panel.Editor -> EditorSheet(vm, send, close)
                        Panel.Prompt -> PromptTierSheet(vm, close)
                        Panel.Doctor -> DoctorSheet(vm, close)

                        Panel.Tools -> {
                            var names by remember { mutableStateOf<List<String>?>(null) }
                            val effectiveMode =
                                if (vm.sandboxInstalled && !vm.safeMode) Mode.Yolo else vm.mode
                            LaunchedEffect(chat.project.path, effectiveMode, vm.safeMode, chat.delegate) {
                                names =
                                    vm.androidAgent?.tools(
                                        chat.project.path.ifBlank { vm.workspacePath },
                                        effectiveMode,
                                        vm.safeMode,
                                        chat.delegate,
                                    ) ?: emptyList()
                            }
                            Option(
                                if (vm.sandboxInstalled) Icons.Rounded.Terminal else vm.mode.icon,
                                if (vm.sandboxInstalled) tr(en, "Полные права в ${vm.activeDistroName} Linux", "Full access in ${vm.activeDistroName} Linux") else vm.mode.localizedTitle(en),
                                if (vm.sandboxInstalled) tr(en, "Среда: ${vm.activeDistroName} Linux (proot · /workspace)", "Env: ${vm.activeDistroName} Linux (proot · /workspace)")
                                else tr(en, "Среда: /system/bin/sh", "Env: /system/bin/sh"),
                            ) {
                                vm.panel = if (vm.sandboxInstalled) Panel.Sandbox else Panel.Mode
                            }
                            names?.forEach { tool ->
                                Option(Icons.Rounded.Build, tool, tr(en, "Доступен модели", "Available to model")) {}
                            }
                                ?: Text(
                                    tr(en, "Загрузка списка инструментов…", "Loading tools…"),
                                    Modifier.padding(14.dp),
                                    color = muted,
                                )
                        }

                        Panel.Diff -> {
                            var diffText by remember { mutableStateOf<String?>(null) }
                            LaunchedEffect(chat.project.path) {
                                diffText =
                                    vm.androidAgent?.diff(
                                        chat.project.path.ifBlank { vm.workspacePath }
                                    ) ?: ""
                            }
                            if (diffText == null) {
                                Text(tr(en, "Проверяю git diff…", "Checking git diff…"), Modifier.padding(14.dp), color = muted, fontSize = 13.sp)
                            } else {
                                val rawDiff = localizeNativeMessage(diffText.orEmpty(), en)
                                val stats = remember(rawDiff) { diffStats(rawDiff) }
                                val highlighted = rememberHighlightedCode(rawDiff, "diff")
                                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                                    if (stats != (0 to 0)) {
                                        Row(
                                            Modifier.fillMaxWidth(),
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                                        ) {
                                            if (stats.first > 0) FlashBadge("+${stats.first}", mint)
                                            if (stats.second > 0) FlashBadge("−${stats.second}", MaterialTheme.colorScheme.error)
                                            Spacer(Modifier.weight(1f))
                                            if (vm.active == null && !vm.compacting) {
                                                FlashPill(label = tr(en, "Коммит", "Commit"), icon = Icons.Rounded.AutoAwesome, selected = true) {
                                                    if (vm.active == null && !vm.compacting) {
                                                        close()
                                                        vm.send(
                                                            tr(
                                                                en,
                                                                "Проверь git status и git diff и сделай аккуратный коммит с понятным сообщением.",
                                                                "Check git status and git diff and create a clean commit with a clear message.",
                                                            )
                                                        )
                                                    }
                                                }
                                            }
                                            FlashPill(label = tr(en, "Копировать", "Copy"), icon = Icons.Rounded.ContentCopy) {
                                                scope.launch {
                                                    clipboard.setClipEntry(
                                                        ClipData.newPlainText("Git Diff", rawDiff).toClipEntry()
                                                    )
                                                    Toast.makeText(context, tr(en, "Diff скопирован", "Diff copied"), Toast.LENGTH_SHORT).show()
                                                }
                                            }
                                        }
                                    }
                                    FlashCard(radius = FlashRadius.Code, backgroundColor = panel, borderColor = edge) {
                                        SelectionContainer {
                                            Text(
                                                highlighted,
                                                Modifier.fillMaxWidth()
                                                    .heightIn(max = 360.dp)
                                                    .verticalScroll(rememberScrollState())
                                                    .horizontalScroll(rememberScrollState())
                                                    .padding(13.dp),
                                                fontFamily = FontFamily.Monospace,
                                                fontSize = 12.sp,
                                                lineHeight = 18.sp,
                                                color = ink,
                                                softWrap = false,
                                            )
                                        }
                                    }
                                }
                            }
                        }

                        Panel.Memory -> {
                            var text by remember { mutableStateOf<String?>(null) }
                            var saving by remember { mutableStateOf(false) }
                            LaunchedEffect(Unit) {
                                text = vm.androidAgent?.memoryGet() ?: ""
                            }
                            if (text == null) {
                                Text(tr(en, "Загружаю память…", "Loading memory…"), Modifier.padding(14.dp), color = muted)
                            } else {
                                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                                    Text(
                                        tr(
                                            en,
                                            "Файл ~/.flashagent/memory/MEMORY.md. Подключается к контексту агента.",
                                            "File ~/.flashagent/memory/MEMORY.md. Loaded into agent context.",
                                        ),
                                        fontSize = 12.sp,
                                        color = muted,
                                    )
                                    FlashField(
                                        value = text!!,
                                        onValueChange = { text = it },
                                        singleLine = false,
                                        minLines = 6,
                                        maxLines = 14,
                                        mono = true,
                                        placeholder = tr(en, "Заметки, предпочтения, детали проекта…", "Notes, preferences, project details…"),
                                    )
                                    FlashButton(
                                        text = if (saving) tr(en, "Сохраняю…", "Saving…") else tr(en, "Сохранить память", "Save memory"),
                                        enabled = !saving,
                                        loading = saving,
                                        modifier = Modifier.fillMaxWidth(),
                                    ) {
                                        val agent = vm.androidAgent ?: return@FlashButton
                                        saving = true
                                        scope.launch {
                                            runCatching { agent.memorySave(text.orEmpty()) }
                                                .onSuccess {
                                                    Toast.makeText(
                                                            context,
                                                            tr(en, "Память сохранена", "Memory saved"),
                                                            Toast.LENGTH_SHORT,
                                                        )
                                                        .show()
                                                    close()
                                                }
                                            saving = false
                                        }
                                    }
                                }
                            }
                        }

                        Panel.Rules -> {
                            var rulesText by remember { mutableStateOf<String?>(null) }
                            LaunchedEffect(chat.project.path) {
                                rulesText =
                                    vm.androidAgent?.rules(
                                        chat.project.path.ifBlank { vm.workspacePath }
                                    ) ?: ""
                            }
                            if (rulesText == null) {
                                Text(tr(en, "Ищу AGENTS.md / правила проекта…", "Looking for AGENTS.md / project rules…"), Modifier.padding(14.dp), color = muted)
                            } else {
                                SelectionContainer {
                                    Text(
                                        rulesText.orEmpty(),
                                        Modifier.padding(12.dp),
                                        fontFamily = FontFamily.Monospace,
                                        fontSize = 12.sp,
                                        lineHeight = 17.sp,
                                    )
                                }
                            }
                        }

                        Panel.Export -> {
                            val turnContentKey = chat.turns.map { Triple(it.prompt, it.text, it.model) }
                            val md =
                                remember(chat.session, chat.displayTitle, en, turnContentKey) {
                                    buildString {
                                        append("# FlashAgent · ${chat.displayTitle}\n\n")
                                        val userHeader = tr(en, "Пользователь", "User")
                                        chat.turns.forEach { t ->
                                            append("## $userHeader\n\n${t.prompt}\n\n")
                                            if (t.text.isNotBlank()) {
                                                append("## FlashAgent (${vm.displayModelName(t.model)})\n\n${t.text}\n\n")
                                            }
                                        }
                                    }
                                }
                            val saveMd =
                                androidx.activity.compose.rememberLauncherForActivityResult(
                                    androidx.activity.result.contract.ActivityResultContracts.CreateDocument(
                                        "text/markdown"
                                    )
                                ) { uri ->
                                    if (uri != null) {
                                        scope.launch(kotlinx.coroutines.Dispatchers.IO) {
                                            runCatching {
                                                context.contentResolver.openOutputStream(uri, "wt")?.use {
                                                    it.write(md.toByteArray())
                                                }
                                            }
                                            kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Main) {
                                                Toast.makeText(context, tr(en, "Файл .md сохранён", ".md file saved"), Toast.LENGTH_SHORT).show()
                                                close()
                                            }
                                        }
                                    }
                                }
                            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    FlashButton(
                                        text = tr(en, "Копировать", "Copy"),
                                        icon = Icons.Rounded.ContentCopy,
                                        modifier = Modifier.weight(1f),
                                    ) {
                                        scope.launch {
                                            clipboard.setClipEntry(
                                                ClipData.newPlainText("FlashAgent Chat", md).toClipEntry()
                                            )
                                            Toast.makeText(context, tr(en, "Markdown скопирован", "Markdown copied"), Toast.LENGTH_SHORT).show()
                                            close()
                                        }
                                    }
                                    FlashButton(
                                        text = tr(en, "Поделиться", "Share"),
                                        primary = false,
                                        icon = Icons.Rounded.Share,
                                        modifier = Modifier.weight(1f),
                                    ) {
                                        val share =
                                            android.content.Intent(android.content.Intent.ACTION_SEND).apply {
                                                type = "text/markdown"
                                                putExtra(android.content.Intent.EXTRA_SUBJECT, chat.displayTitle)
                                                putExtra(android.content.Intent.EXTRA_TEXT, md)
                                            }
                                        context.startActivity(android.content.Intent.createChooser(share, tr(en, "Экспорт чата", "Export chat")))
                                    }
                                }
                                FlashButton(
                                    text = tr(en, "Сохранить как .md файл", "Save as .md file"),
                                    primary = false,
                                    icon = Icons.Rounded.Download,
                                    modifier = Modifier.fillMaxWidth(),
                                ) {
                                    val safeName =
                                        chat.displayTitle.replace(Regex("[^a-zA-Z0-9а-яА-Я._-]"), "_").take(40).ifBlank { "chat" }
                                    saveMd.launch("$safeName.md")
                                }
                                FlashCard(radius = FlashRadius.Code) {
                                    SelectionContainer {
                                        Text(
                                            md,
                                            Modifier.heightIn(max = 260.dp)
                                                .verticalScroll(rememberScrollState())
                                                .padding(12.dp),
                                            fontFamily = FontFamily.Monospace,
                                            fontSize = 12.sp,
                                            lineHeight = 17.sp,
                                        )
                                    }
                                }
                            }
                        }

                        Panel.Agents -> {
                            FlashToggleRow(
                                title = tr(en, "Разрешить субагентов (agent)", "Allow subagents (agent)"),
                                subtitle = tr(en, "До 3 read-only субагентов параллельно", "Up to 3 read-only subagents in parallel"),
                                checked = chat.delegate,
                                onCheckedChange = { chat.delegate = it },
                            )
                            val kids =
                                (vm.agentTurn ?: chat.turns.lastOrNull())?.children?.values.orEmpty()
                            if (kids.isEmpty()) {
                                Text(
                                    tr(
                                        en,
                                        "Активных субагентов нет. Включи делегирование, чтобы модель могла вызывать read-only субагентов (researcher, reviewer, planner).",
                                        "No active subagents. Enable delegation so the model can spawn read-only subagents (researcher, reviewer, planner).",
                                    ),
                                    Modifier.padding(14.dp),
                                    color = muted,
                                    fontSize = 13.sp,
                                    lineHeight = 19.sp,
                                )
                            } else {
                                kids.forEach { child ->
                                    Option(
                                        Icons.Rounded.SmartToy,
                                        "${child.role} · ${child.state}",
                                        child.task.take(180),
                                    ) {}
                                }
                            }
                        }

                        Panel.Mode -> {
                            val available =
                                if (vm.yoloUnlocked) Mode.entries
                                else Mode.entries.filter { it != Mode.Yolo }
                            available.forEach { option ->
                                Option(
                                    option.icon,
                                    option.localizedTitle(en),
                                    option.localizedInfo(en),
                                    selected = vm.mode == option,
                                ) {
                                    vm.mode = option
                                    close()
                                }
                            }
                        }

                        Panel.Files -> {
                            Option(Icons.Rounded.Image, tr(en, "Изображение", "Image"), tr(en, "Выбрать на телефоне", "Pick from device")) {
                                picker.launch(
                                    androidx.activity.result.PickVisualMediaRequest(
                                        androidx.activity.result.contract.ActivityResultContracts
                                            .PickVisualMedia
                                            .ImageOnly
                                    )
                                )
                            }
                            Option(
                                Icons.Rounded.Description,
                                tr(en, "Текстовый файл", "Text file"),
                                tr(en, "UTF-8 · до 256 КБ", "UTF-8 · up to 256 KB"),
                            ) {
                                document.launch(arrayOf("*/*"))
                            }
                            Option(
                                Icons.Rounded.FolderCopy,
                                tr(en, "Файлы проекта", "Project files"),
                                tr(en, "Просмотр, правка, импорт и экспорт", "Browse, edit, import and export"),
                            ) {
                                vm.panel = Panel.Workspace
                            }
                            Option(
                                Icons.Rounded.Terminal,
                                tr(en, "Терминал (/sh)", "Terminal (/sh)"),
                                if (vm.sandboxInstalled) tr(en, "${vm.activeDistroName} Linux и Android sh", "${vm.activeDistroName} Linux & Android sh")
                                else "Android /system/bin/sh",
                            ) {
                                val ws = vm.chat.project.path.ifBlank { vm.workspacePath }
                                close()
                                TerminalActivity.launch(context, ws, vm.activeDistroId)
                            }
                            HorizontalDivider(Modifier.padding(vertical = 6.dp), color = edge)
                            if (!vm.sandboxInstalled) {
                                Option(vm.mode.icon, vm.mode.localizedTitle(en)) { vm.panel = Panel.Mode }
                            }
                            Option(Icons.Rounded.Psychology, "${tr(en, "Усилие", "Effort")} · ${formatEffortLabel(chat.effort)}") {
                                vm.panel = Panel.Effort
                            }
                            Option(Icons.Rounded.DataUsage, tr(en, "Контекст (/context)", "Context (/context)")) {
                                vm.panel = Panel.Context
                            }
                        }

                        Panel.Context -> {
                            val pct = (vm.contextFill * 100f).roundToInt()
                            val used = vm.contextUsedTokens
                            val cap = vm.contextWindow
                            val warnPct = (vm.config?.contextWarnThreshold ?: 80).let { if (it in 50..95) it else 0 }
                            val warnRatio = if (warnPct > 0) warnPct / 100f else Float.POSITIVE_INFINITY
                            val barColor =
                                when {
                                    vm.contextFill >= 0.90f -> MaterialTheme.colorScheme.error
                                    vm.contextFill >= warnRatio ->
                                        if (lightMode) Color(0xffc06500) else Color(0xffffb957)
                                    else -> accent
                                }
                            val totals = chat.totals()
                            val totalIn = totals.inputTokens
                            val totalOut = totals.outputTokens
                            val totalCached = totals.cachedTokens

                            FlashCard(
                                modifier = Modifier.padding(bottom = 10.dp),
                                backgroundColor = elevated,
                                radius = FlashRadius.Card,
                            ) {
                                Column(
                                    Modifier.padding(14.dp),
                                    verticalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Row(
                                        Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text(
                                            vm.modelLabel,
                                            fontWeight = FontWeight.SemiBold,
                                            fontSize = 14.sp,
                                            color = ink,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                            modifier = Modifier.weight(1f),
                                        )
                                        Text(
                                            "$pct%",
                                            fontFamily = FontFamily.Monospace,
                                            fontWeight = FontWeight.Bold,
                                            fontSize = 14.sp,
                                            color = barColor,
                                        )
                                    }
                                    LinearProgressIndicator(
                                        progress = { vm.contextFill },
                                        color = barColor,
                                        trackColor = edge,
                                        modifier =
                                            Modifier.fillMaxWidth()
                                                .height(7.dp)
                                                .clip(RoundedCornerShape(4.dp)),
                                    )
                                    Text(
                                        tr(
                                            en,
                                            "${formatTokens(used)} / ${formatTokens(cap.toLong())} токенов · ходов: ${chat.turns.size}",
                                            "${formatTokens(used)} / ${formatTokens(cap.toLong())} tokens · turns: ${chat.turns.size}",
                                        ),
                                        fontSize = 12.sp,
                                        color = muted,
                                        fontFamily = FontFamily.Monospace,
                                    )
                                    if (totalIn > 0 || totalOut > 0) {
                                        Text(
                                            tr(en, "Сессия: ", "Session: ") +
                                                "↑ ${formatTokens(totalIn)}  ↓ ${formatTokens(totalOut)}" +
                                                if (totalCached > 0) tr(en, "  кэш ${formatTokens(totalCached)}", "  cached ${formatTokens(totalCached)}") else "",
                                            fontSize = 12.sp,
                                            color = muted,
                                            fontFamily = FontFamily.Monospace,
                                        )
                                    }
                                    if (chat.turns.isNotEmpty()) {
                                        var showFocus by remember { mutableStateOf(false) }
                                        var customFocus by remember { mutableStateOf("") }
                                        val lastCompaction =
                                            chat.compactions.lastOrNull { it.state == CompactionState.Done }
                                        if (lastCompaction != null && lastCompaction.windowBefore > 0) {
                                            Text(
                                                tr(
                                                    en,
                                                    "Последнее сжатие: ${formatTokens(lastCompaction.windowBefore)} → ${formatTokens(lastCompaction.windowAfter)}",
                                                    "Last compaction: ${formatTokens(lastCompaction.windowBefore)} → ${formatTokens(lastCompaction.windowAfter)}",
                                                ),
                                                fontSize = 11.5.sp,
                                                color = mint,
                                                fontFamily = FontFamily.Monospace,
                                            )
                                        }
                                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                            FlashPill(
                                                label = if (vm.compacting) tr(en, "Сжимаю…", "Compacting…") else tr(en, "Сжать", "Compact"),
                                                icon = Icons.Rounded.Compress,
                                                selected = true,
                                                modifier = Modifier.weight(1f),
                                            ) {
                                                if (!vm.compacting && vm.compactContext()) {
                                                    close()
                                                }
                                            }
                                            FlashPill(
                                                label = tr(en, "Фокус", "Focus"),
                                                icon = Icons.Rounded.Tune,
                                                selected = showFocus,
                                                modifier = Modifier.weight(1f),
                                            ) {
                                                showFocus = !showFocus
                                            }
                                            FlashPill(
                                                label = "MD",
                                                icon = Icons.Rounded.Description,
                                                modifier = Modifier.weight(0.8f),
                                            ) {
                                                vm.panel = Panel.Export
                                            }
                                        }
                                        AnimatedVisibility(showFocus) {
                                            Column(
                                                Modifier.padding(top = 4.dp),
                                                verticalArrangement = Arrangement.spacedBy(8.dp),
                                            ) {
                                                Row(
                                                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                                ) {
                                                    FlashPill(label = tr(en, "Код и архитектура", "Code & architecture")) {
                                                        if (vm.compactContext(tr(en, "Сохрани детали кода, файлы, схемы и архитектуру", "Preserve code details, files, schemas and architecture"))) close()
                                                    }
                                                    FlashPill(label = tr(en, "Цели и задачи", "Goals & tasks")) {
                                                        if (vm.compactContext(tr(en, "Сохрани требования, оставшиеся задачи и план", "Preserve requirements, remaining tasks and plan"))) close()
                                                    }
                                                }
                                                Row(
                                                    Modifier.fillMaxWidth(),
                                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                                    verticalAlignment = Alignment.CenterVertically,
                                                ) {
                                                    FlashField(
                                                        value = customFocus,
                                                        onValueChange = { customFocus = it },
                                                        placeholder = tr(en, "Свой фокус для /compact…", "Custom focus for /compact…"),
                                                        modifier = Modifier.weight(1f),
                                                    )
                                                    FlashButton(
                                                        text = "OK",
                                                        enabled = !vm.compacting && customFocus.isNotBlank(),
                                                    ) {
                                                        if (vm.compactContext(customFocus)) close()
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            Option(
                                Icons.Rounded.FolderOpen,
                                tr(en, "Папка проекта", "Project folder"),
                                displayPath(chat.project.path.ifBlank { vm.workspacePath }),
                            ) {
                                vm.panel = Panel.Projects
                            }
                            Option(
                                Icons.Rounded.Terminal,
                                tr(en, "Linux-песочница", "Linux sandbox"),
                                if (vm.sandboxInstalled) tr(en, "${vm.activeDistroName} Linux · полные права", "${vm.activeDistroName} Linux · full access")
                                else tr(en, "Установить Linux", "Install Linux"),
                            ) {
                                vm.panel = Panel.Sandbox
                            }
                            Option(Icons.Rounded.Difference, tr(en, "Изменения Git (/diff)", "Git changes (/diff)")) {
                                vm.panel = Panel.Diff
                            }
                            Option(Icons.Rounded.Flag, tr(en, "Цель сессии (/goal)", "Session goal (/goal)"), chat.goal.ifBlank { tr(en, "Не задана", "Not set") }) {
                                vm.panel = Panel.Goal
                            }
                            Option(Icons.Rounded.Extension, tr(en, "Навыки (/skills)", "Skills (/skills)")) {
                                vm.panel = Panel.Skills
                            }
                            Option(Icons.Rounded.Hub, tr(en, "Серверы MCP (/mcp)", "MCP servers (/mcp)")) {
                                vm.panel = Panel.Mcp
                            }
                            Option(Icons.Rounded.Tune, tr(en, "Системный промпт (/prompt)", "System prompt (/prompt)"), vm.promptTier) {
                                vm.panel = Panel.Prompt
                            }
                            Option(Icons.Rounded.History, tr(en, "Память FlashAgent (/memory)", "FlashAgent memory (/memory)")) {
                                vm.panel = Panel.Memory
                            }
                            Option(Icons.Rounded.Description, tr(en, "Правила проекта (/rules)", "Project rules (/rules)")) {
                                vm.panel = Panel.Rules
                            }
                            Option(Icons.Rounded.Build, tr(en, "Инструменты (/tools)", "Tools (/tools)")) {
                                vm.panel = Panel.Tools
                            }
                            Option(Icons.Rounded.SmartToy, tr(en, "Субагенты (/agents)", "Subagents (/agents)")) {
                                vm.panel = Panel.Agents
                            }
                            Option(Icons.Rounded.NotificationsNone, tr(en, "Журнал событий (/notices)", "Event log (/notices)"), "${vm.notices.size}") {
                                vm.panel = Panel.Notices
                            }
                            Option(Icons.Rounded.Psychology, "${tr(en, "Усилие", "Effort")} · ${formatEffortLabel(chat.effort)}") {
                                vm.panel = Panel.Effort
                            }
                        }
                    }
                }
            }
            }
        }
    }
}

private fun formatTokens(n: Long): String =
    when {
        n >= 1_000_000L -> "%.1fM".format(n / 1_000_000f)
        n >= 1_000L -> "%.1fk".format(n / 1_000f)
        else -> n.toString()
    }
