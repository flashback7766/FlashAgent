package dev.flashagent.mobile

import android.view.View
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.ui.graphics.graphicsLayer
import kotlinx.coroutines.CancellationException
import androidx.compose.animation.*
import androidx.compose.animation.core.tween
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.DirectionsRun
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.center
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionOnScreen
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.toSize
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

private enum class SettingsPage(val ru: String, val en: String) {
    Root("Настройки", "Settings"),
    General("Общие", "General"),
    Updates("Обновления", "Updates"),
    Ui("Интерфейс", "Interface"),
    Llm("Модель и LLM", "Model & LLM"),
    Goal("Цель (/goal)", "Goal (/goal)"),
    Tools("Инструменты", "Tools"),
    Style("Стиль и характер", "Style & traits"),
    Orchestrator("Оркестратор", "Orchestrator"),
    Subagents("Субагенты", "Subagents"),
}

@Composable
internal fun SettingsSheet(
    vm: Demo,
    activityView: View,
    reveal: ThemeReveal,
    close: () -> Unit,
) {
    var page by remember {
        val initial =
            vm.settingsPage?.let { name -> SettingsPage.entries.firstOrNull { it.name == name } }
                ?: SettingsPage.Root
        vm.settingsPage = null
        mutableStateOf(initial)
    }
    val cfg = vm.config
    val scope = rememberCoroutineScope()
    val systemDark = isSystemInDarkTheme()
    val isLight = lightMode

    var backProgress by remember { mutableFloatStateOf(0f) }
    PredictiveBackHandler(enabled = page != SettingsPage.Root) { progress ->
        try {
            progress.collect { ev -> backProgress = ev.progress.coerceIn(0f, 1f) }
            backProgress = 0f
            page = SettingsPage.Root
        } catch (_: CancellationException) {
            backProgress = 0f
        }
    }

    val en = LocalEnglish.current
    AnimatedContent(
        targetState = page,
        modifier =
            Modifier.graphicsLayer {
                translationX = backProgress * 28.dp.toPx()
                alpha = 1f - backProgress * 0.16f
            },
        transitionSpec = {
            val forward = targetState != SettingsPage.Root
            val dir = if (forward) 1 else -1
            (fadeIn(tween(180)) + slideInHorizontally { dir * it / 8 }) togetherWith
                (fadeOut(tween(120)) + slideOutHorizontally { -dir * it / 8 })
        },
        label = "SettingsSubmenu",
    ) { current ->
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            if (current != SettingsPage.Root) {
                FlashBackHeader(title = tr(en, current.ru, current.en)) { page = SettingsPage.Root }
            }

            when (current) {
                SettingsPage.Root -> {
                    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        FlashCard(backgroundColor = elevated, radius = FlashRadius.Card) {
                            FlashRow(
                                Icons.Rounded.Tune,
                                tr(en, "Общие", "General"),
                                "${vm.providerName} · ${if (vm.sandboxInstalled) tr(en, "песочница ${vm.activeDistroName}", "${vm.activeDistroName} sandbox") else vm.mode.localizedTitle(en)}${if (vm.safeMode) tr(en, " · Безопасный", " · Safe") else ""}",
                                showChevron = true,
                            ) { page = SettingsPage.General }
                            FlashDivider(startIndent = 46.dp)
                            FlashRow(
                                Icons.Rounded.Palette,
                                tr(en, "Интерфейс", "Interface"),
                                "${vm.theme.localizedTitle(en)} · ${tr(en, "маскот", "mascot")} ${if (vm.showMascot) tr(en, "вкл", "on") else tr(en, "выкл", "off")}",
                                showChevron = true,
                            ) { page = SettingsPage.Ui }
                            FlashDivider(startIndent = 46.dp)
                            FlashRow(
                                Icons.Rounded.Psychology,
                                tr(en, "Модель и LLM", "Model & LLM"),
                                "${formatEffortLabel(vm.chat.effort)} · ${localizeSamplingPreset(cfg?.samplingPreset ?: "Coding", en)} · t=${"%.2f".format(cfg?.temperature ?: 0.6f)}",
                                showChevron = true,
                            ) { page = SettingsPage.Llm }
                        }

                        FlashCard(backgroundColor = elevated, radius = FlashRadius.Card) {
                            FlashRow(
                                Icons.Rounded.Hub,
                                tr(en, "Оркестратор", "Orchestrator"),
                                cfg?.activeOrchestrator?.ifBlank { null } ?: tr(en, "Выкл (одна модель)", "Off (single model)"),
                                showChevron = true,
                            ) { page = SettingsPage.Orchestrator }
                            FlashDivider(startIndent = 46.dp)
                            FlashRow(
                                Icons.Rounded.Build,
                                tr(en, "Инструменты и песочница", "Tools & sandbox"),
                                (if (vm.sandboxInstalled) "${vm.activeDistroName} Linux" else "/system/bin/sh") +
                                    if ((cfg?.disabledTools?.size ?: 0) > 0) tr(en, " · откл. ${cfg!!.disabledTools.size}", " · off ${cfg!!.disabledTools.size}")
                                    else tr(en, " · все включены", " · all enabled"),
                                showChevron = true,
                            ) { page = SettingsPage.Tools }
                            FlashDivider(startIndent = 46.dp)
                            FlashRow(
                                Icons.Rounded.SmartToy,
                                tr(en, "Субагенты", "Subagents"),
                                tr(
                                    en,
                                    "${cfg?.subagentRoles?.size ?: 3} ролей · делегирование ${if (vm.chat.delegate) "вкл" else "выкл"}",
                                    "${cfg?.subagentRoles?.size ?: 3} roles · delegation ${if (vm.chat.delegate) "on" else "off"}",
                                ),
                                showChevron = true,
                            ) { page = SettingsPage.Subagents }
                        }

                        FlashCard(backgroundColor = elevated, radius = FlashRadius.Card) {
                            FlashRow(
                                Icons.Rounded.AutoAwesome,
                                tr(en, "Стиль и характер", "Style & traits"),
                                localizeBaseStyle(cfg?.baseStyle ?: "Default", en),
                                showChevron = true,
                            ) { page = SettingsPage.Style }
                            FlashDivider(startIndent = 46.dp)
                            FlashRow(
                                Icons.Rounded.Flag,
                                tr(en, "Цель (/goal)", "Goal (/goal)"),
                                tr(en, "Шаги: ${limitLabel(cfg?.goalMaxSteps ?: 0)} · Время: ${minutesLabel(cfg?.goalMaxMinutes ?: 0, en)}", "Steps: ${limitLabel(cfg?.goalMaxSteps ?: 0)} · Time: ${minutesLabel(cfg?.goalMaxMinutes ?: 0, en)}"),
                                showChevron = true,
                            ) { page = SettingsPage.Goal }
                            FlashDivider(startIndent = 46.dp)
                            FlashRow(
                                Icons.Rounded.SystemUpdate,
                                tr(en, "Обновления", "Updates"),
                                "${localizeUpdateChannel(cfg?.updateChannel ?: "Beta", en)} · b800",
                                showChevron = true,
                            ) { page = SettingsPage.Updates }
                        }
                    }
                }

                SettingsPage.General -> {
                    var yoloArmed by remember { mutableStateOf(false) }
                    FlashRow(
                        Icons.Rounded.Cloud,
                        tr(en, "Провайдер", "Provider"),
                        "${vm.providerName} · ${vm.activeConnection?.url.orEmpty()}",
                        showChevron = true,
                    ) {
                        vm.panel = Panel.Providers
                    }
                    FlashRow(
                        Icons.Rounded.Memory,
                        tr(en, "Активная модель", "Active model"),
                        vm.modelLabel,
                        showChevron = true,
                    ) {
                        vm.panel = Panel.Models
                    }
                    FlashRow(
                        Icons.Rounded.FolderOpen,
                        tr(en, "Папка проекта", "Project folder"),
                        displayPath(vm.chat.project.path.ifBlank { vm.workspacePath }),
                        showChevron = true,
                    ) {
                        vm.panel = Panel.Projects
                    }
                    if (!vm.sandboxInstalled) {
                        FlashRow(vm.mode.icon, tr(en, "Режим доступа", "Permission mode"), vm.mode.localizedTitle(en), showChevron = true) {
                            vm.panel = Panel.Mode
                        }
                        FlashRow(
                            Icons.Rounded.Bolt,
                            tr(en, "Режим YOLO", "YOLO mode"),
                            when {
                                vm.yoloUnlocked -> tr(en, "Вкл · доступен выбор YOLO без фильтров и подтверждений", "On · YOLO available without guards or approvals")
                                yoloArmed -> tr(en, "Нажми ещё раз: без фильтров, любые инструменты и команды", "Tap again: no guards, any tools and commands")
                                else -> tr(en, "Выкл · только обычные режимы доступа", "Off · standard permission modes only")
                            },
                            selected = vm.yoloUnlocked,
                        ) {
                            if (vm.yoloUnlocked) {
                                vm.yoloUnlocked = false
                                yoloArmed = false
                                if (vm.mode == Mode.Yolo) vm.mode = Mode.Manual
                                vm.patchConfig { put("yoloEnabled", false) }
                            } else if (!yoloArmed) {
                                yoloArmed = true
                            } else {
                                vm.yoloUnlocked = true
                                yoloArmed = false
                                vm.patchConfig { put("yoloEnabled", true) }
                            }
                        }
                    } else {
                        FlashRow(
                            Icons.Rounded.Terminal,
                            tr(en, "Права в Linux-песочнице", "Linux sandbox permissions"),
                            tr(en, "Полные права внутри ${vm.activeDistroName} proot (/workspace)", "Full access inside ${vm.activeDistroName} proot (/workspace)"),
                            selected = true,
                        ) {
                            vm.panel = Panel.Sandbox
                        }
                    }
                    HorizontalDivider(Modifier.padding(vertical = 6.dp), color = edge)
                    FlashToggleRow(
                        tr(en, "Безопасный режим", "Safe mode"),
                        tr(en, "Только чтение и правки внутри проекта; без shell, сети и субагентов", "Read & edit inside project only; no shell, web or subagents"),
                        vm.safeMode,
                    ) { enabled ->
                        vm.safeMode = enabled
                        vm.patchConfig { put("safeMode", enabled) }
                    }
                    FlashToggleRow(
                        tr(en, "Краш-репорты", "Crash reports"),
                        tr(en, "Сохранять стек ошибки локально в ~/.flashagent/crash.log", "Save stack traces locally to ~/.flashagent/crash.log"),
                        cfg?.crashReports ?: true,
                    ) { v ->
                        vm.patchConfig { put("crashReports", v) }
                    }
                    FlashToggleRow(
                        tr(en, "Автосохранение сессий", "Auto-save sessions"),
                        tr(en, "Восстанавливать чаты после перезапуска", "Restore chats after restart"),
                        cfg?.autoSaveSessions ?: true,
                    ) { v ->
                        vm.patchConfig { put("autoSaveSessions", v) }
                    }
                    FlashSectionLabel(tr(en, "Язык интерфейса", "Interface language"))
                    FlashSegment(
                        options =
                            listOf(
                                "auto" to tr(en, "Система", "System"),
                                "ru" to "Русский",
                                "en" to "English",
                            ),
                        selected = vm.languageMode,
                        onSelect = { next ->
                            vm.languageMode = next
                            vm.patchConfig { put("interfaceLanguage", next) }
                        },
                    )
                    HorizontalDivider(Modifier.padding(vertical = 6.dp), color = edge)
                    FlashSectionLabel(tr(en, "Голосовой ввод", "Voice input"))
                    FlashSegment(
                        options =
                            listOf(
                                "ondevice" to tr(en, "Встроенный", "On-device"),
                                "whisper" to "Whisper",
                            ),
                        selected = vm.voiceEngine,
                        onSelect = { vm.voiceEngine = it },
                    )
                    Spacer(Modifier.height(4.dp))
                    FlashSegment(
                        options =
                            listOf(
                                "ru" to "Русский",
                                "en" to "English",
                                "auto" to tr(en, "Авто", "Auto"),
                            ),
                        selected = vm.voiceLanguage,
                        onSelect = { vm.voiceLanguage = it },
                    )
                    if (vm.voiceEngine == "whisper") {
                        Spacer(Modifier.height(4.dp))
                        FlashField(
                            value = vm.whisperUrl,
                            onValueChange = { vm.whisperUrl = it },
                            label = tr(en, "Whisper API URL (пусто = локальный whisper-cli)", "Whisper API URL (empty = local whisper-cli)"),
                            placeholder = "http://192.168.1.10:8080/v1",
                            mono = true,
                        )
                        FlashField(
                            value = vm.whisperModel,
                            onValueChange = { vm.whisperModel = it },
                            label = tr(en, "Модель Whisper", "Whisper model"),
                            placeholder = "ggml-tiny.bin / whisper-1",
                            mono = true,
                        )
                        if (vm.whisperUrl.isBlank()) {
                            var dlBusy by remember { mutableStateOf(false) }
                            var dlMsg by remember { mutableStateOf<String?>(null) }
                            FlashButton(
                                text =
                                    if (dlBusy) tr(en, "Скачиваю ggml-tiny…", "Downloading ggml-tiny…")
                                    else tr(en, "Скачать ggml-tiny (~75 МБ) в песочницу", "Download ggml-tiny (~75 MB) to sandbox"),
                                primary = false,
                                loading = dlBusy,
                                enabled = !dlBusy && vm.sandboxInstalled,
                                icon = Icons.Rounded.Download,
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                val sandbox = vm.androidAgent?.sandbox ?: return@FlashButton
                                dlBusy = true
                                dlMsg = null
                                scope.launch {
                                    val res =
                                        kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                                            runCatching {
                                                val target = java.io.File(sandbox.rootfs, "root/.whisper/ggml-tiny.bin")
                                                target.parentFile?.mkdirs()
                                                val conn =
                                                    (java.net.URL(
                                                            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin"
                                                        )
                                                        .openConnection() as java.net.HttpURLConnection)
                                                        .apply {
                                                            connectTimeout = 15_000
                                                            readTimeout = 60_000
                                                            instanceFollowRedirects = true
                                                        }
                                                try {
                                                    check(conn.responseCode in 200..299) { "HTTP ${conn.responseCode}" }
                                                    conn.inputStream.use { inp ->
                                                        java.io.FileOutputStream(target).use { out ->
                                                            inp.copyTo(out, 32 * 1024)
                                                        }
                                                    }
                                                } finally {
                                                    conn.disconnect()
                                                }
                                                target.length()
                                            }
                                        }
                                    res.onSuccess { bytes ->
                                        vm.whisperModel = "ggml-tiny.bin"
                                        dlMsg = tr(en, "Сохранено (${bytes / (1024 * 1024)} МБ).", "Saved (${bytes / (1024 * 1024)} MB).")
                                    }.onFailure { err ->
                                        dlMsg = err.message ?: tr(en, "Ошибка загрузки.", "Download failed.")
                                    }
                                    dlBusy = false
                                }
                            }
                            dlMsg?.let { Text(it, fontSize = 12.sp, color = muted) }
                        }
                    }
                    HorizontalDivider(Modifier.padding(vertical = 6.dp), color = edge)
                    FlashRow(
                        Icons.Rounded.Security,
                        tr(en, "Разрешения приложения", "App permissions"),
                        tr(en, "Файлы, микрофон и уведомления", "Files, microphone and notifications"),
                        showChevron = true,
                    ) {
                        close()
                        vm.showPermissionsSheet = true
                    }
                    FlashRow(
                        Icons.Rounded.HealthAndSafety,
                        tr(en, "Диагностика системы (/doctor)", "System diagnostics (/doctor)"),
                        tr(en, "Проверить API, песочницу, права и рабочую папку", "Check API, sandbox, permissions and workspace"),
                        showChevron = true,
                    ) {
                        vm.panel = Panel.Doctor
                    }
                    FlashRow(
                        Icons.Rounded.RocketLaunch,
                        tr(en, "Мастер настройки (Setup Wizard)", "Setup Wizard"),
                        tr(en, "Запустить мастер снова и добавить сервер", "Re-run setup wizard and add a server"),
                        showChevron = true,
                    ) {
                        close()
                        vm.forceWizard = true
                    }
                }

                SettingsPage.Updates -> {
                    FlashToggleRow(
                        tr(en, "Автопроверка обновлений", "Auto-check updates"),
                        tr(en, "Проверять новые релизы FlashAgent", "Check for new FlashAgent releases"),
                        cfg?.autoCheckUpdates ?: true,
                    ) { v ->
                        vm.patchConfig { put("autoCheckUpdates", v) }
                    }
                    val ch = cfg?.updateChannel ?: "Beta"
                    FlashRow(
                        Icons.Rounded.TrackChanges,
                        tr(en, "Канал выпусков", "Release channel"),
                        if (ch == "Stable") tr(en, "Стабильный · проверенные релизы", "Stable · stable releases")
                        else tr(en, "Бета · свежие сборки (b800)", "Beta · latest builds (b800)"),
                        trailing = localizeUpdateChannel(ch, en),
                    ) {
                        val next = if (ch == "Stable") "Beta" else "Stable"
                        vm.patchConfig { put("updateChannel", next) }
                    }
                    FlashRow(
                        Icons.Rounded.Info,
                        tr(en, "Версия сборки", "Build version"),
                        "FlashAgent Mobile · ${androidx.compose.ui.res.stringResource(R.string.app_version)}",
                        trailing = "b800",
                    ) {}
                    var checking by remember { mutableStateOf(false) }
                    var releaseInfo by remember { mutableStateOf<String?>(null) }
                    Spacer(Modifier.height(6.dp))
                    FlashButton(
                        text = if (checking) tr(en, "Проверяю релизы…", "Checking releases…") else tr(en, "Проверить обновления", "Check for updates"),
                        primary = false,
                        loading = checking,
                        icon = Icons.Rounded.Refresh,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        if (checking) return@FlashButton
                        checking = true
                        scope.launch {
                            val result =
                                kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                                    runCatching {
                                        val conn =
                                            (java.net.URL(
                                                    "https://api.github.com/repos/flashback7766/FlashAgent/releases?per_page=3"
                                                )
                                                .openConnection() as java.net.HttpURLConnection)
                                                .apply {
                                                    connectTimeout = 10_000
                                                    readTimeout = 10_000
                                                    setRequestProperty("Accept", "application/vnd.github+json")
                                                    setRequestProperty("User-Agent", "FlashAgent-Mobile-b800")
                                                }
                                        try {
                                            if (conn.responseCode !in 200..299) {
                                                tr(
                                                    en,
                                                    "Текущая сборка b800 · GitHub вернул HTTP ${conn.responseCode}",
                                                    "Current build b800 · GitHub returned HTTP ${conn.responseCode}",
                                                )
                                            } else {
                                                val arr = JSONArray(conn.inputStream.bufferedReader().use { it.readText() })
                                                if (arr.length() == 0) {
                                                    tr(en, "Установлена актуальная сборка b800", "Build b800 is up to date")
                                                } else {
                                                    val top = arr.getJSONObject(0)
                                                    val tag = top.optString("tag_name", "b800")
                                                    val name = top.optString("name", tag)
                                                    if (tag.contains("b800", ignoreCase = true)) {
                                                        tr(en, "У тебя последняя версия · $name", "You are on the latest version · $name")
                                                    } else {
                                                        tr(en, "Доступен релиз: $name ($tag)", "Release available: $name ($tag)")
                                                    }
                                                }
                                            }
                                        } finally {
                                            conn.disconnect()
                                        }
                                    }.getOrElse { tr(en, "Не удалось проверить: ${it.message}", "Failed to check: ${it.message}") }
                                }
                            releaseInfo = result
                            vm.logNotice(tr(en, "Обновления", "Updates"), result)
                            checking = false
                        }
                    }
                    releaseInfo?.let {
                        Text(it, Modifier.padding(top = 6.dp, start = 4.dp), fontSize = 12.5.sp, color = muted)
                    }
                }

                SettingsPage.Ui -> {
                    FlashSectionLabel(tr(en, "Тема", "Theme"))
                    Row(
                        Modifier.fillMaxWidth()
                            .clip(RoundedCornerShape(FlashRadius.Control))
                            .background(elevated)
                            .padding(3.dp),
                        horizontalArrangement = Arrangement.spacedBy(3.dp),
                    ) {
                        ThemeMode.entries.forEach { mode ->
                            val selected = vm.theme == mode
                            var origin by remember { mutableStateOf<Offset?>(null) }
                            val bg by
                                animateColorAsState(
                                    if (selected) panel else Color.Transparent,
                                    label = "ThemeSegBg",
                                )
                            Box(
                                modifier =
                                    Modifier.weight(1f)
                                        .onGloballyPositioned {
                                            origin = it.positionOnScreen() + it.size.toSize().center
                                        }
                                        .clip(RoundedCornerShape(9.dp))
                                        .background(bg)
                                        .clickable {
                                            if (vm.theme == mode) return@clickable
                                            val willBeDark =
                                                mode == ThemeMode.Dark ||
                                                    (mode == ThemeMode.System && systemDark)
                                            val paletteChanges = willBeDark == isLight
                                            if (vm.motion && paletteChanges && origin != null) {
                                                reveal.play(activityView, origin!!) {
                                                    vm.theme = mode
                                                }
                                            } else vm.theme = mode
                                        }
                                        .padding(vertical = 9.dp),
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(
                                    mode.localizedTitle(en),
                                    fontSize = 13.sp,
                                    fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                                    color = if (selected) ink else muted,
                                    textAlign = TextAlign.Center,
                                )
                            }
                        }
                    }

                    Spacer(Modifier.height(6.dp))
                    FlashSectionLabel(tr(en, "Акцент", "Accent"))
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        val swatches = if (isLight) dayAccents else accents
                        swatches.forEachIndexed { i, color ->
                            val selected = vm.accent == i
                            Box(
                                Modifier.size(32.dp)
                                    .clip(CircleShape)
                                    .background(color)
                                    .then(
                                        if (selected) Modifier.border(2.dp, ink, CircleShape)
                                        else Modifier
                                    )
                                    .clickable { vm.accent = i },
                                contentAlignment = Alignment.Center,
                            ) {
                                if (selected) {
                                    Icon(
                                        Icons.Rounded.Check,
                                        null,
                                        Modifier.size(16.dp),
                                        if (isLight && i == 0) Color.White else Color.Black.copy(0.75f),
                                    )
                                }
                            }
                        }
                    }

                    FlashDivider(Modifier.padding(vertical = 6.dp))
                    FlashToggleRow(
                        tr(en, "Чёрный AMOLED", "AMOLED black"),
                        tr(en, "Чистый #000000 фон в тёмной теме", "Pure #000000 background in dark mode"),
                        vm.amoled,
                    ) {
                        vm.amoled = it
                    }
                    FlashToggleRow(
                        tr(en, "Маскот Swift", "Swift mascot"),
                        tr(en, "Анимированный маскот на стартовом экране", "Animated mascot on the home screen"),
                        vm.showMascot,
                    ) { v ->
                        vm.showMascot = v
                        vm.patchConfig { put("showMascot", v) }
                    }
                    FlashToggleRow(
                        tr(en, "Prefill / кэш", "Prefill / cache"),
                        tr(en, "Показывать кэшированные токены", "Show cached tokens"),
                        cfg?.showTtft ?: true,
                    ) { v ->
                        vm.patchConfig { put("showTtft", v) }
                    }
                    FlashToggleRow(
                        tr(en, "Токены и статистика", "Tokens & stats"),
                        tr(en, "Показывать счётчик токенов под ответами", "Show token counters below replies"),
                        vm.showTokens,
                    ) { v ->
                        vm.showTokens = v
                        vm.patchConfig { put("showTokens", v) }
                    }
                    FlashToggleRow(
                        tr(en, "Уведомления буфера", "Clipboard toasts"),
                        tr(en, "Подтверждать копирование", "Confirm when copied"),
                        cfg?.showToasts ?: true,
                    ) { v ->
                        vm.patchConfig { put("showToasts", v) }
                    }
                    FlashToggleRow(
                        tr(en, "Анимации", "Animations"),
                        tr(en, "Пружины, переходы и переливы", "Springs, transitions and glows"),
                        vm.motion,
                    ) { v ->
                        vm.motion = v
                        vm.patchConfig { put("animations", v) }
                    }
                    FlashToggleRow(
                        tr(en, "Виброотклик", "Haptics"),
                        tr(en, "Тактильная отдача при нажатиях", "Tactile feedback on interactions"),
                        vm.haptics,
                    ) {
                        vm.haptics = it
                    }
                    FlashToggleRow(
                        tr(en, "Звуковые эффекты", "Sound effects"),
                        tr(en, "Свой сигнал завершения агента, подтверждения и Whisper", "Custom chimes for agent done, approval and Whisper voice"),
                        vm.soundEffects,
                    ) {
                        vm.soundEffects = it
                        if (it) FlashSounds.playDone(activityView.context, true)
                    }
                    if (vm.soundEffects) {
                        Row(
                            Modifier.fillMaxWidth().padding(top = 4.dp, bottom = 2.dp),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            FlashPill(label = tr(en, "Готово", "Done"), icon = Icons.AutoMirrored.Rounded.VolumeUp) {
                                FlashSounds.playDone(activityView.context, true)
                            }
                            FlashPill(label = tr(en, "Подтв.", "Approval"), icon = Icons.Rounded.NotificationsActive) {
                                FlashSounds.playApproval(activityView.context, true)
                            }
                            FlashPill(label = tr(en, "Микрофон", "Voice"), icon = Icons.Rounded.Mic) {
                                FlashSounds.playVoiceStart(activityView.context, true)
                            }
                        }
                    }
                }

                SettingsPage.Llm -> {
                    FlashRow(
                        Icons.Rounded.Psychology,
                        tr(en, "Уровень рассуждения", "Reasoning effort"),
                        tr(en, "Доступные пресеты активной модели", "Available presets for the active model"),
                        trailing = formatEffortLabel(vm.chat.effort),
                        showChevron = true,
                    ) {
                        vm.panel = Panel.Effort
                    }
                    val warn = cfg?.contextWarnThreshold ?: 80
                    val warnSteps = listOf(0, 65, 75, 80, 90)
                    FlashRow(
                        Icons.Rounded.WarningAmber,
                        tr(en, "Предупреждение контекста", "Context warning"),
                        if (warn == 0) tr(en, "Выкл", "Off") else tr(en, "Предупреждать при заполнении окна", "Warn when context window fills up"),
                        trailing = if (warn == 0) "off" else "$warn%",
                    ) {
                        val next = warnSteps[(warnSteps.indexOf(warn) + 1) % warnSteps.size]
                        vm.patchConfig { put("contextWarnThreshold", next) }
                    }
                    FlashToggleRow(
                        tr(en, "Автосжатие истории", "Auto-compact history"),
                        tr(en, "Сжимать контекст при приближении к лимиту окна", "Compact context when approaching the window limit"),
                        cfg?.autoCompactContext ?: true,
                    ) { v ->
                        vm.patchConfig { put("autoCompactContext", v) }
                    }
                    val compactPct = cfg?.contextCompactThreshold ?: 0
                    val compactSteps = listOf(0, 75, 85, 90)
                    FlashRow(
                        Icons.Rounded.Compress,
                        tr(en, "Порог автосжатия", "Auto-compact threshold"),
                        if (compactPct == 0) tr(en, "Авто (по размеру окна)", "Auto (based on window size)") else tr(en, "Сжимать при $compactPct%", "Compact at $compactPct%"),
                        trailing = if (compactPct == 0) tr(en, "авто", "auto") else "$compactPct%",
                    ) {
                        val next = compactSteps[(compactSteps.indexOf(compactPct) + 1) % compactSteps.size]
                        vm.patchConfig { put("contextCompactThreshold", next) }
                    }
                    FlashToggleRow(
                        tr(en, "Прогрев кэша", "Prompt cache warm-up"),
                        tr(en, "Прогревать системный префикс для локального сервера", "Warm up system prefix for local server"),
                        cfg?.autoWarmPromptCache ?: false,
                    ) { v ->
                        vm.patchConfig { put("autoWarmPromptCache", v) }
                    }
                    FlashToggleRow(
                        tr(en, "Веб-инструменты", "Web tools"),
                        tr(en, "web_search (DuckDuckGo) и web_fetch", "web_search (DuckDuckGo) and web_fetch"),
                        cfg?.webTools ?: true,
                    ) { v ->
                        vm.patchConfig { put("webTools", v) }
                    }
                    val retries = cfg?.networkRetries ?: 2
                    FlashRow(
                        Icons.Rounded.Refresh,
                        tr(en, "Повторы сети", "Network retries"),
                        if (retries == 0) tr(en, "Без повторов", "No retries") else tr(en, "Автоповтор при сбое / 429", "Auto-retry on failure / 429"),
                        trailing = retries.toString(),
                    ) {
                        val next = (retries + 1) % 6
                        vm.patchConfig { put("networkRetries", next) }
                    }

                    HorizontalDivider(Modifier.padding(vertical = 8.dp), color = edge)
                    FlashSectionLabel(tr(en, "Пресет сэмплинга", "Sampling preset"))
                    val presetName = cfg?.samplingPreset ?: "Coding"
                    Row(
                        Modifier.fillMaxWidth()
                            .horizontalScroll(rememberScrollState())
                            .padding(vertical = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        listOf("Coding", "MtpCoding", "Mtp", "Chatting", "MtpChatting", "Precise", "Gemma", "Custom")
                            .forEach { preset ->
                                FlashPill(
                                    label = localizeSamplingPreset(preset, en),
                                    selected = presetName == preset,
                                    onClick = { vm.patchConfig { put("samplingPreset", preset) } },
                                )
                            }
                    }

                    Spacer(Modifier.height(6.dp))
                    var temp by remember(cfg?.temperature) { mutableFloatStateOf(cfg?.temperature ?: 0.6f) }
                    FlashCard(backgroundColor = elevated, radius = 14.dp) {
                        Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp)) {
                            Row(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(tr(en, "Температура", "Temperature"), fontSize = 13.5.sp, fontWeight = FontWeight.Medium, color = ink)
                                FlashBadge("%.2f".format(temp), accent)
                            }
                            Slider(
                                value = temp,
                                onValueChange = { temp = (it * 20).roundToInt() / 20f },
                                onValueChangeFinished = { vm.patchConfig { put("temperature", temp.toDouble()) } },
                                valueRange = 0f..1.5f,
                                colors =
                                    SliderDefaults.colors(
                                        thumbColor = accent,
                                        activeTrackColor = accent,
                                        inactiveTrackColor = strongEdge,
                                    ),
                            )
                        }
                    }
                }

                SettingsPage.Goal -> {
                    val steps = cfg?.goalMaxSteps ?: 0
                    val stepChoices = listOf(0, 15, 30, 60, 120)
                    FlashRow(
                        Icons.AutoMirrored.Rounded.DirectionsRun,
                        tr(en, "Лимит шагов", "Step limit"),
                        tr(en, "Максимум итераций в автономной цели", "Maximum iterations per autonomous goal"),
                        trailing = limitLabel(steps),
                    ) {
                        val next = stepChoices[(stepChoices.indexOf(steps) + 1) % stepChoices.size]
                        vm.patchConfig { put("goalMaxSteps", next) }
                    }
                    val mins = cfg?.goalMaxMinutes ?: 0
                    val minChoices = listOf(0, 5, 15, 30, 60)
                    FlashRow(
                        Icons.Rounded.Timer,
                        tr(en, "Лимит времени", "Time limit"),
                        tr(en, "Максимальная длительность /goal", "Maximum duration for /goal"),
                        trailing = minutesLabel(mins, en),
                    ) {
                        val next = minChoices[(minChoices.indexOf(mins) + 1) % minChoices.size]
                        vm.patchConfig { put("goalMaxMinutes", next) }
                    }
                    val toks = cfg?.goalMaxOutputTokens ?: 0L
                    val tokChoices = listOf(0L, 16_000L, 32_000L, 64_000L, 128_000L)
                    FlashRow(
                        Icons.Rounded.DataUsage,
                        tr(en, "Лимит выходных токенов", "Output token limit"),
                        tr(en, "Бюджет генерации для одной цели", "Generation budget per goal"),
                        trailing = if (toks <= 0L) "∞" else "${toks / 1000}k",
                    ) {
                        val next = tokChoices[(tokChoices.indexOf(toks) + 1) % tokChoices.size]
                        vm.patchConfig { put("goalMaxOutputTokens", next) }
                    }
                }

                SettingsPage.Tools -> {
                    var testing by remember { mutableStateOf(false) }
                    var testResult by remember { mutableStateOf<Pair<Boolean, String>?>(null) }

                    FlashRow(
                        Icons.Rounded.Terminal,
                        tr(en, "Linux-песочница (${vm.activeDistroName})", "Linux sandbox (${vm.activeDistroName})"),
                        if (vm.sandboxInstalled) tr(en, "Активна · /workspace", "Active · /workspace") else tr(en, "Не установлена", "Not installed"),
                        selected = vm.sandboxInstalled,
                        showChevron = true,
                    ) {
                        vm.panel = Panel.Sandbox
                    }
                    FlashRow(
                        Icons.Rounded.Wifi,
                        tr(en, "android_sh · Беспроводной ADB", "android_sh · Wireless ADB"),
                        tr(en, "Встроенные права adb shell (uid=2000) без ПК и песочницы", "Built-in adb shell (uid=2000) without PC or sandbox"),
                        showChevron = true,
                    ) {
                        vm.panel = Panel.Adb
                    }
                    FlashRow(
                        Icons.Rounded.Science,
                        if (testing) tr(en, "Проверяю вызов инструментов…", "Testing tool calling…")
                        else tr(en, "Тест инструментов", "Tool calling test"),
                        testResult?.second?.let { localizeNativeMessage(it, en) }
                            ?: tr(
                                en,
                                "Проверить, умеет ли ${vm.modelLabel} вызывать инструменты",
                                "Check if ${vm.modelLabel} supports tool calling",
                            ),
                    ) {
                        val agent = vm.androidAgent ?: return@FlashRow
                        if (testing) return@FlashRow
                        testing = true
                        scope.launch {
                            testResult = runCatching { agent.runToolTest() }
                                .getOrElse { false to (it.message ?: tr(en, "Ошибка теста", "Test failed")) }
                            testing = false
                        }
                    }
                    HorizontalDivider(Modifier.padding(vertical = 8.dp), color = edge)
                    FlashSectionLabel(tr(en, "Включение инструментов", "Enable tools"))
                    val disabled = cfg?.disabledTools.orEmpty().toSet()
                    listOf(
                        "read" to tr(en, "Чтение файлов", "Read files"),
                        "search" to tr(en, "Поиск по проекту", "Search project"),
                        "edit" to tr(en, "Создание и редактирование файлов", "Create & edit files"),
                        "run_shell" to tr(en, "Выполнение команд (${vm.activeDistroName} Linux)", "Shell commands (${vm.activeDistroName} Linux)"),
                        "android_sh" to tr(en, "Нативный Android /system/bin/sh", "Native Android /system/bin/sh"),
                        "git" to tr(en, "Git: статус, diff и журнал", "Git status / diff / log"),
                        "web_search" to tr(en, "Поиск в интернете", "Web search"),
                        "web_fetch" to tr(en, "Загрузка веб-страниц", "Fetch web pages"),
                        "agent" to tr(en, "Субагенты", "Subagents"),
                    ).forEach { (id, desc) ->
                        FlashToggleRow(id, desc, id !in disabled) { enabled ->
                            val next = disabled.toMutableSet()
                            if (enabled) next.remove(id) else next.add(id)
                            vm.patchConfig {
                                put("disabledTools", JSONArray(next.toList()))
                            }
                        }
                    }
                }

                SettingsPage.Style -> {
                    val base = cfg?.baseStyle ?: "Default"
                    FlashSectionLabel(tr(en, "Базовый стиль и тон", "Base style & tone"))
                    Row(
                        Modifier.fillMaxWidth()
                            .horizontalScroll(rememberScrollState())
                            .padding(vertical = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        listOf(
                            "Default",
                            "Professional",
                            "Friendly",
                            "Candid",
                            "Quirky",
                            "Efficient",
                            "Cynical",
                            "Cybersecurity",
                            "Tsundere",
                        ).forEach { style ->
                            FlashPill(
                                label = localizeBaseStyle(style, en),
                                selected = base == style,
                                onClick = { vm.patchConfig { put("baseStyle", style) } },
                            )
                        }
                    }
                    HorizontalDivider(Modifier.padding(vertical = 8.dp), color = edge)
                    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        TraitRow(tr(en, "Теплота", "Warmth"), cfg?.traitWarm ?: "Default", en) { lvl ->
                            vm.patchConfig { put("traitWarm", lvl) }
                        }
                        TraitRow(tr(en, "Энтузиазм", "Enthusiasm"), cfg?.traitEnthusiastic ?: "Default", en) { lvl ->
                            vm.patchConfig { put("traitEnthusiastic", lvl) }
                        }
                        TraitRow(tr(en, "Заголовки и списки", "Headers & lists"), cfg?.traitHeadersLists ?: "Default", en) { lvl ->
                            vm.patchConfig { put("traitHeadersLists", lvl) }
                        }
                        TraitRow(tr(en, "Эмодзи", "Emoji"), cfg?.traitEmoji ?: "Default", en) { lvl ->
                            vm.patchConfig { put("traitEmoji", lvl) }
                        }
                    }
                }

                SettingsPage.Orchestrator -> {
                    val activeOrch = cfg?.activeOrchestrator.orEmpty()
                    val presets = cfg?.orchestratorPresets.orEmpty()
                    FlashRow(
                        Icons.Rounded.Person,
                        tr(en, "Одна модель (Выкл)", "Single model (Off)"),
                        tr(en, "Обычный режим без разделения на планировщик и исполнителя", "Standard mode without planner/executor split"),
                        selected = activeOrch.isBlank(),
                    ) {
                        vm.patchConfig { put("activeOrchestrator", "") }
                    }
                    presets.forEach { p ->
                        Row(
                            Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Box(Modifier.weight(1f)) {
                                FlashRow(
                                    Icons.Rounded.Hub,
                                    p.name,
                                    "${vm.displayModelName(p.plannerModel)} → ${vm.displayModelName(p.executorModel)}",
                                    selected = activeOrch.equals(p.name, ignoreCase = true),
                                ) {
                                    vm.patchConfig { put("activeOrchestrator", p.name) }
                                }
                            }
                            Box(
                                Modifier.size(34.dp)
                                    .clip(CircleShape)
                                    .clickable {
                                        vm.patchConfig { put("deleteOrchestratorPreset", p.name) }
                                    },
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(Icons.Rounded.DeleteOutline, tr(en, "Удалить", "Delete"), Modifier.size(17.dp), muted)
                            }
                        }
                    }
                    FlashDivider(Modifier.padding(vertical = 8.dp))
                    Text(
                        tr(
                            en,
                            "Планировщик ставит задачу и проверяет результат; Исполнитель работает автономно в фоне, а при сбое передаёт лог Планировщику на восстановление.",
                            "Planner plans and verifies; Executor works autonomously in the background and automatically hands failures back to Planner for recovery.",
                        ),
                        Modifier.padding(horizontal = 4.dp),
                        fontSize = 12.sp,
                        lineHeight = 17.sp,
                        color = muted,
                    )

                    var newName by remember { mutableStateOf("") }
                    var plannerProv by remember { mutableStateOf(vm.providerName) }
                    var plannerModel by remember { mutableStateOf(vm.activeConnection?.model.orEmpty()) }
                    var executorProv by remember { mutableStateOf(vm.providerName) }
                    var executorModel by remember { mutableStateOf(vm.activeConnection?.model.orEmpty()) }
                    FlashDivider(Modifier.padding(vertical = 8.dp))
                    FlashSectionLabel(tr(en, "Новый пресет оркестратора", "New orchestrator preset"))
                    Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
                        RoleModelPickerCard(
                            vm = vm,
                            title = tr(en, "Планировщик", "Planner"),
                            subtitle = tr(en, "Думает и строит план", "Plans and breaks down tasks"),
                            selectedProvider = plannerProv,
                            selectedModel = plannerModel,
                            en = en,
                            onPick = { p, m ->
                                plannerProv = p
                                plannerModel = m
                            },
                        )
                        RoleModelPickerCard(
                            vm = vm,
                            title = tr(en, "Исполнитель", "Executor"),
                            subtitle = tr(en, "Быстро выполняет правки и команды", "Fast edits and command execution"),
                            selectedProvider = executorProv,
                            selectedModel = executorModel,
                            en = en,
                            onPick = { p, m ->
                                executorProv = p
                                executorModel = m
                            },
                        )
                        val autoName =
                            "${vm.displayModelName(plannerModel).take(14)} → ${vm.displayModelName(executorModel).take(14)}"
                        FlashField(
                            value = newName,
                            onValueChange = { newName = it },
                            label = tr(en, "Название (необязательно)", "Name (optional)"),
                            placeholder = autoName,
                        )
                        FlashButton(
                            text = tr(en, "Добавить пресет", "Add preset"),
                            primary = true,
                            icon = Icons.Rounded.Add,
                            enabled = plannerModel.isNotBlank() && executorModel.isNotBlank(),
                            modifier = Modifier.fillMaxWidth(),
                            onClick = {
                                if (plannerModel.isBlank() || executorModel.isBlank()) return@FlashButton
                                val finalName = newName.trim().ifBlank { autoName }
                                vm.patchConfig {
                                    put(
                                        "addOrchestratorPreset",
                                        JSONObject()
                                            .put("name", finalName)
                                            .put("plannerProvider", plannerProv)
                                            .put("plannerModel", plannerModel.trim())
                                            .put("executorProvider", executorProv)
                                            .put("executorModel", executorModel.trim()),
                                    )
                                }
                                newName = ""
                            },
                        )
                    }
                }

                SettingsPage.Subagents -> {
                    FlashToggleRow(
                        tr(en, "Разрешить делегирование (agent)", "Allow delegation (agent)"),
                        tr(en, "Модель сможет запускать до 3 read-only субагентов параллельно", "Model can spawn up to 3 read-only subagents in parallel"),
                        vm.chat.delegate,
                    ) { vm.chat.delegate = it }
                    HorizontalDivider(Modifier.padding(vertical = 8.dp), color = edge)
                    FlashSectionLabel(tr(en, "Доступные роли субагентов", "Available subagent roles"))
                    (cfg?.subagentRoles ?: listOf("researcher", "reviewer", "planner")).forEach { role ->
                        FlashRow(Icons.Rounded.SmartToy, role, tr(en, "Read-only профиль FlashAgent", "FlashAgent read-only profile")) {}
                    }
                }
            }
        }
    }
}

@Composable
private fun RoleModelPickerCard(
    vm: Demo,
    title: String,
    subtitle: String,
    selectedProvider: String,
    selectedModel: String,
    en: Boolean,
    onPick: (provider: String, model: String) -> Unit,
) {
    val agent = vm.androidAgent
    val saved = vm.config?.providers.orEmpty()
    val prov = saved.firstOrNull { it.name.equals(selectedProvider, ignoreCase = true) }
    var loading by remember { mutableStateOf(false) }
    var models by remember(selectedProvider) {
        mutableStateOf(vm.discoveredModels[selectedProvider].orEmpty())
    }
    var err by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(selectedProvider) {
        err = null
        val cached = vm.discoveredModels[selectedProvider].orEmpty()
        if (cached.isNotEmpty() || agent == null || prov == null) {
            models = cached
            return@LaunchedEffect
        }
        loading = true
        runCatching {
            val res = agent.discover(prov.protocol, prov.url, "", prov.userAgent, prov.name)
            vm.discoveredModels[prov.name] = res.models
            res.models.forEach { vm.registerModelDisplayName(it.id, it.displayName) }
            models = res.models
        }.onFailure { err = it.message }
        loading = false
    }

    FlashCard(backgroundColor = elevated, radius = 14.dp) {
        Column(
            Modifier.fillMaxWidth().padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text(title, fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold, color = ink)
                    Text(subtitle, fontSize = 11.5.sp, color = muted)
                }
                FlashBadge(vm.displayModelName(selectedModel).ifBlank { tr(en, "не выбрана", "none") }, accent)
            }
            if (saved.isNotEmpty()) {
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    saved.forEach { p ->
                        FlashPill(
                            label = p.name,
                            selected = p.name.equals(selectedProvider, ignoreCase = true),
                            onClick = { onPick(p.name, p.model.ifBlank { selectedModel }) },
                        )
                    }
                }
            }
            when {
                loading -> {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        CircularProgressIndicator(Modifier.size(13.dp), strokeWidth = 1.6.dp, color = accent)
                        Text(tr(en, "Загружаю модели…", "Loading models…"), fontSize = 12.sp, color = muted)
                    }
                }
                models.isNotEmpty() -> {
                    Row(
                        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        models.take(24).forEach { m ->
                            val label = m.displayName.ifBlank { prettifyModelId(m.id) }
                            FlashPill(
                                label = label,
                                selected = m.id == selectedModel,
                                onClick = { onPick(selectedProvider, m.id) },
                            )
                        }
                    }
                }
                else -> {
                    if (err != null) {
                        Text(err!!, fontSize = 11.5.sp, color = MaterialTheme.colorScheme.error)
                    }
                    FlashField(
                        value = selectedModel,
                        onValueChange = { onPick(selectedProvider, it) },
                        placeholder = tr(en, "ID модели…", "Model ID…"),
                        mono = true,
                    )
                }
            }
        }
    }
}

@Composable
private fun TraitRow(title: String, value: String, en: Boolean, onSelect: (String) -> Unit) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(title, fontSize = 13.5.sp, fontWeight = FontWeight.Medium, color = ink)
        FlashSegment(
            options =
                listOf(
                    "Less" to tr(en, "Меньше", "Less"),
                    "Default" to tr(en, "Обычно", "Default"),
                    "More" to tr(en, "Больше", "More"),
                ),
            selected = value,
            onSelect = onSelect,
        )
    }
}

private fun limitLabel(steps: Int) = if (steps <= 0) "∞" else "$steps"

private fun minutesLabel(minutes: Int, en: Boolean) =
    if (minutes <= 0) "∞" else tr(en, "${minutes}м", "${minutes}m")
