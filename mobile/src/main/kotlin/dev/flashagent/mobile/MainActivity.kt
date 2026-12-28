package dev.flashagent.mobile

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.PredictiveBackHandler
import androidx.activity.compose.setContent
import androidx.compose.ui.graphics.graphicsLayer
import kotlinx.coroutines.CancellationException
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.animation.*
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.lifecycleScope
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class MainActivity : ComponentActivity() {
    private val vm by viewModels<Demo>()

    private data class PendingShare(val text: String? = null, val imagePath: String? = null)

    private val pendingShares = mutableStateListOf<PendingShare>()

    private fun copySharedImageToCache(uri: Uri): String? =
        runCatching {
            val mime = contentResolver.getType(uri).orEmpty().lowercase()
            val ext =
                when {
                    mime.contains("png") -> "png"
                    mime.contains("webp") -> "webp"
                    mime.contains("gif") -> "gif"
                    else -> "jpg"
                }
            val dir = File(cacheDir, "shared_images").apply { mkdirs() }
            val dest = File(dir, "share_${System.currentTimeMillis()}_${uri.hashCode().toUInt()}.$ext")
            contentResolver.openInputStream(uri)?.use { input ->
                dest.outputStream().use { output -> input.copyTo(output) }
            } ?: return@runCatching null
            if (dest.length() > 0L) dest.absolutePath else {
                dest.delete()
                null
            }
        }.getOrNull()

    private fun applySharePayload(payload: PendingShare) {
        val shared = payload.text?.trim().orEmpty()
        if (shared.isNotEmpty()) {
            vm.chat.draft = if (vm.chat.draft.isBlank()) shared else "${vm.chat.draft}\n\n$shared"
        }
        val imagePath = payload.imagePath
        if (!imagePath.isNullOrBlank()) {
            vm.chat.image = imagePath
        }
    }

    private fun enqueueShare(payload: PendingShare) {
        if (payload.text.isNullOrBlank() && payload.imagePath.isNullOrBlank()) return
        if (vm.ready) {
            applySharePayload(payload)
        } else {
            pendingShares.add(payload)
        }
    }

    private fun handleShareIntent(intent: Intent?) {
        if (intent?.action != Intent.ACTION_SEND) return
        val type = intent.type.orEmpty().lowercase()
        val sharedText = intent.getStringExtra(Intent.EXTRA_TEXT)?.trim()?.takeIf { it.isNotEmpty() }
        val streamUri =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
            } else {
                @Suppress("DEPRECATION")
                intent.getParcelableExtra(Intent.EXTRA_STREAM)
            }
        val isImageStream =
            streamUri != null &&
                (type.startsWith("image/") ||
                    type == "*/*" &&
                        contentResolver.getType(streamUri)?.startsWith("image/", ignoreCase = true) == true)
        intent.action = Intent.ACTION_MAIN
        if (isImageStream) {
            lifecycleScope.launch {
                val cachedPath = withContext(Dispatchers.IO) { copySharedImageToCache(streamUri) }
                enqueueShare(PendingShare(text = sharedText, imagePath = cachedPath))
            }
        } else if (sharedText != null) {
            enqueueShare(PendingShare(text = sharedText))
        }
    }

    override fun onStart() {
        super.onStart()
        AgentForegroundService.appInForeground = true
        AgentForegroundService.clearDone(this)
        if (LocalAdbManager.hasSavedPairing(this) && !LocalAdbManager.isConnectedNow()) {
            lifecycleScope.launch(Dispatchers.IO) {
                runCatching { LocalAdbManager.get(applicationContext).ensureConnected(3_500L) }
            }
        }
    }

    override fun onStop() {
        AgentForegroundService.appInForeground = false
        vm.flushStorage()
        super.onStop()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleShareIntent(intent)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(SystemBarStyle.dark(0), SystemBarStyle.dark(0))
        val prefs = getSharedPreferences("appearance", MODE_PRIVATE)
        val statsPrefs = getSharedPreferences("session_stats", MODE_PRIVATE)
        if (!vm.loaded) {
            vm.loaded = true
            vm.archivedStats =
                SessionTotals(
                    chats = statsPrefs.getInt("chats", 0),
                    turns = statsPrefs.getInt("turns", 0),
                    actions = statsPrefs.getInt("actions", 0),
                    inputTokens = statsPrefs.getLong("inputTokens", 0L),
                    outputTokens = statsPrefs.getLong("outputTokens", 0L),
                    cachedTokens = statsPrefs.getLong("cachedTokens", 0L),
                    durationMs = statsPrefs.getLong("durationMs", 0L),
                )
            vm.onPersistStats = { s ->
                statsPrefs
                    .edit()
                    .putInt("chats", s.chats)
                    .putInt("turns", s.turns)
                    .putInt("actions", s.actions)
                    .putLong("inputTokens", s.inputTokens)
                    .putLong("outputTokens", s.outputTokens)
                    .putLong("cachedTokens", s.cachedTokens)
                    .putLong("durationMs", s.durationMs)
                    .apply()
            }
            vm.loadModelDisplayNames(prefs.getString("modelDisplayNames", null))
            vm.client = AndroidAgent(applicationContext)
            vm.languageMode = prefs.getString("languageMode", "auto") ?: "auto"
            val initialEn = vm.isEnglish
            appLanguageEnglish = initialEn
            vm.androidAgent?.useEnglish = initialEn
            AgentForegroundService.useEnglish = initialEn
            vm.restore(applicationContext)
            vm.theme =
                ThemeMode.entries.firstOrNull { it.name == prefs.getString("theme", null) }
                    ?: ThemeMode.Dark
            vm.hideHandle = prefs.getBoolean("hideHandle", true)
            vm.amoled = prefs.getBoolean("amoled", false)
            vm.accent = prefs.getInt("accent", 0).coerceIn(accents.indices)
            vm.motion = prefs.getBoolean("motion", true)
            vm.haptics = prefs.getBoolean("haptics", true)
            vm.soundEffects = prefs.getBoolean("soundEffects", false)
            AgentForegroundService.ensureAlertChannels(applicationContext)
            vm.voiceEngine = prefs.getString("voiceEngine", "whisper") ?: "whisper"
            vm.voiceLanguage = prefs.getString("voiceLanguage", "auto") ?: "auto"
            vm.whisperUrl = prefs.getString("whisperUrl", "") ?: ""
            vm.whisperModel = prefs.getString("whisperModel", "ggml-tiny.bin") ?: "ggml-tiny.bin"
            vm.permissionsPrompted = prefs.getBoolean("permissionsPrompted", false)
        }
        handleShareIntent(intent)
        setContent {
            LaunchedEffect(vm.ready, pendingShares.size) {
                if (vm.ready && pendingShares.isNotEmpty()) {
                    val items = pendingShares.toList()
                    pendingShares.clear()
                    items.forEach { applySharePayload(it) }
                }
            }
            LaunchedEffect(vm.languageMode) {
                val en = vm.isEnglish
                appLanguageEnglish = en
                vm.androidAgent?.useEnglish = en
                AgentForegroundService.useEnglish = en
                AgentForegroundService.ensureAlertChannels(applicationContext)
            }
            LaunchedEffect(vm.modelDisplayNames.toMap()) {
                if (vm.modelDisplayNames.isNotEmpty()) {
                    prefs
                        .edit()
                        .putString("modelDisplayNames", vm.exportModelDisplayNames())
                        .apply()
                }
            }
            LaunchedEffect(
                vm.theme,
                vm.hideHandle,
                vm.amoled,
                vm.accent,
                vm.motion,
                vm.haptics,
                vm.soundEffects,
                vm.languageMode,
                vm.voiceEngine,
                vm.voiceLanguage,
                vm.whisperUrl,
                vm.whisperModel,
                vm.permissionsPrompted,
            ) {
                prefs
                    .edit()
                    .putString("theme", vm.theme.name)
                    .putBoolean("hideHandle", vm.hideHandle)
                    .putBoolean("amoled", vm.amoled)
                    .putInt("accent", vm.accent)
                    .putBoolean("motion", vm.motion)
                    .putBoolean("haptics", vm.haptics)
                    .putBoolean("soundEffects", vm.soundEffects)
                    .putString("languageMode", vm.languageMode)
                    .putString("voiceEngine", vm.voiceEngine)
                    .putString("voiceLanguage", vm.voiceLanguage)
                    .putString("whisperUrl", vm.whisperUrl)
                    .putString("whisperModel", vm.whisperModel)
                    .putBoolean("permissionsPrompted", vm.permissionsPrompted)
                    .apply()
            }
            Appearance(vm, window) {
                when {
                    !vm.ready -> Surface(Modifier.fillMaxSize()) {}
                    vm.setupRequired -> SetupWizard(vm) {
                        vm.permissionsPrompted = true
                        vm.forceWizard = false
                    }
                    else -> FlashAgentApp(vm)
                }
            }
        }
    }
}

@Composable
fun FlashAgentApp(vm: Demo) {
    val bg = MaterialTheme.colorScheme.background
    val haptic = LocalHapticFeedback.current
    val keyboard = LocalSoftwareKeyboardController.current
    val focus = LocalFocusManager.current
    val tap = {
        if (vm.haptics) haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
        focus.clearFocus()
        keyboard?.hide()
        Unit
    }
    val show: (Panel) -> Unit = {
        tap()
        vm.panel = it
    }
    val context = LocalContext.current
    LaunchedEffect(Unit) {
        if (!vm.permissionsPrompted && !PermissionsHelper.status(context).allGranted) {
            vm.showPermissionsSheet = true
        }
    }
    if (vm.showPermissionsSheet) {
        val en = LocalEnglish.current
        MenuSheet(
            title = tr(en, "Разрешения FlashAgent", "FlashAgent permissions"),
            onDismiss = {
                vm.permissionsPrompted = true
                vm.showPermissionsSheet = false
            },
        ) { dismiss ->
            PermissionsSheetContent(vm, en) {
                vm.permissionsPrompted = true
                dismiss()
            }
        }
    }
    val notifPermission =
        androidx.activity.compose.rememberLauncherForActivityResult(
            androidx.activity.result.contract.ActivityResultContracts.RequestPermission()
        ) {}
    var askedNotif by remember { mutableStateOf(false) }
    val activeTurn = vm.active
    val liveAction = activeTurn?.actions?.lastOrNull()
    val liveCaption = liveAction?.caption?.takeIf { it.isNotBlank() }
    var trackedTurn by remember { mutableStateOf<Turn?>(null) }
    var lastAlertedApprovalKey by remember { mutableStateOf<String?>(null) }
    val en = LocalEnglish.current
    DisposableEffect(vm) {
        AgentForegroundService.onStopRequested = { vm.stop() }
        onDispose {
            AgentForegroundService.onStopRequested = null
            if (vm.active == null && !vm.compacting) AgentForegroundService.stop(context)
        }
    }
    LaunchedEffect(
        activeTurn,
        activeTurn?.progress,
        activeTurn?.stage,
        liveCaption,
        vm.compacting,
        vm.modelLabel,
        en,
    ) {
        if (activeTurn == null) {
            lastAlertedApprovalKey = null
            val finished = trackedTurn
            if (finished != null && !finished.busy) {
                trackedTurn = null
                val summary =
                    when {
                        finished.failure != null -> finished.failure!!
                        finished.text.isNotBlank() -> finished.text.replace('\n', ' ').trim()
                        finished.stage == Stage.Stopped -> tr(en, "Задача остановлена.", "Task stopped.")
                        else -> tr(en, "Ответ готов.", "Response ready.")
                    }
                if (AgentForegroundService.appInForeground) {
                    if (finished.stage != Stage.Stopped) {
                        FlashSounds.playDone(context, vm.soundEffects)
                    }
                } else {
                    AgentForegroundService.notifyDone(
                        context,
                        "FlashAgent · ${vm.modelLabel}",
                        summary,
                        isApproval = false,
                        soundEnabled = true,
                    )
                }
            }
        }
        if (vm.compacting) {
            AgentForegroundService.update(
                context = context,
                title = "FlashAgent · ${vm.modelLabel}",
                status = tr(en, "Сжимаю контекст разговора…", "Compacting conversation context…"),
            )
            return@LaunchedEffect
        }
        if (activeTurn != null) {
            trackedTurn = activeTurn
            if (
                !askedNotif &&
                    Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                    androidx.core.content.ContextCompat.checkSelfPermission(
                        context,
                        android.Manifest.permission.POST_NOTIFICATIONS,
                    ) != android.content.pm.PackageManager.PERMISSION_GRANTED
            ) {
                askedNotif = true
                notifPermission.launch(android.Manifest.permission.POST_NOTIFICATIONS)
            }
            val statusText =
                when {
                    activeTurn.stage == Stage.Approval ->
                        tr(en, "Ждёт подтверждения действия", "Waiting for action approval")
                    !liveCaption.isNullOrBlank() -> liveCaption
                    activeTurn.progress.isNotBlank() -> activeTurn.progress
                    else -> tr(en, "Выполняю задачу…", "Running task…")
                }
            AgentForegroundService.update(
                context = context,
                title = "FlashAgent · ${vm.modelLabel}",
                status = statusText,
            )
            if (activeTurn.stage == Stage.Approval) {
                val approvalKey = "${activeTurn.id}:${liveAction?.id ?: -1}"
                if (approvalKey != lastAlertedApprovalKey) {
                    lastAlertedApprovalKey = approvalKey
                    if (AgentForegroundService.appInForeground) {
                        FlashSounds.playApproval(context, vm.soundEffects)
                    } else {
                        AgentForegroundService.notifyDone(
                            context,
                            tr(en, "FlashAgent ждёт подтверждения", "FlashAgent needs approval"),
                            liveCaption
                                ?: tr(
                                    en,
                                    "Открой приложение, чтобы разрешить или отклонить действие.",
                                    "Open the app to allow or deny this action.",
                                ),
                            isApproval = true,
                            soundEnabled = true,
                        )
                    }
                }
            } else {
                lastAlertedApprovalKey = null
            }
        } else {
            AgentForegroundService.stop(context)
        }
    }
    Surface(Modifier.fillMaxSize(), color = bg, contentColor = ink) {
        val home = vm.chat.turns.isEmpty()
        val drawer = rememberDrawerState(DrawerValue.Closed)
        val scope = rememberCoroutineScope()
        LaunchedEffect(vm.showHistory) {
            if (vm.showHistory) {
                vm.showHistory = false
                drawer.open()
            }
        }
        fun notice(message: String, error: Boolean = false) {
            vm.logNotice(message, error = error)
            android.widget.Toast.makeText(context, message, android.widget.Toast.LENGTH_SHORT)
                .show()
        }
        val send: (String) -> Unit = { raw ->
            val input = raw.trim().lowercase()
            val cmd = input.substringBefore(' ')
            val argument = input.substringAfter(' ', "").trim()
            if (
                vm.active == null &&
                    !vm.compacting &&
                    cmd.startsWith("/") &&
                    (argument.isEmpty() || cmd in vm.commands) &&
                    cmd.count { it == '/' } == 1
            ) {
                tap()
                if (argument.isNotEmpty()) {
                    if (cmd == "/goal") {
                        vm.chat.goal = raw.trim().substringAfter(' ').trim().take(4000)
                        vm.chat.draft = ""
                        notice(tr(en, "Цель сохранена", "Goal saved"))
                    } else if (cmd == "/effort" && argument in vm.efforts) {
                        vm.chat.effort = argument
                        vm.chat.draft = ""
                        notice("${tr(en, "Усилие", "Effort")} · ${formatEffortLabel(argument, en)}")
                    } else if (cmd == "/compact") {
                        val focus = raw.trim().substringAfter(' ').trim().take(1000)
                        vm.chat.draft = ""
                        if (!vm.compactContext(focus)) {
                            notice(tr(en, "Пока нечего сжимать.", "Nothing to compact yet."))
                        }
                    } else {
                        notice(
                            tr(en, "Выбери параметр через $cmd", "Select a parameter via $cmd")
                        )
                    }
                } else {
                    if (vm.chat.draft.startsWith("/")) vm.chat.draft = ""
                    when (cmd) {
                        "/help",
                        "/" -> vm.panel = Panel.Help
                        "/theme" -> {
                            vm.settingsPage = "Ui"
                            vm.panel = Panel.Settings
                        }
                        "/sampling" -> {
                            vm.settingsPage = "Llm"
                            vm.panel = Panel.Settings
                        }
                        "/settings" -> {
                            vm.settingsPage = null
                            vm.panel = Panel.Settings
                        }
                        "/model" -> vm.panel = Panel.Models
                        "/provider" -> vm.panel = Panel.Providers
                        "/sandbox" -> vm.panel = Panel.Sandbox
                        "/adb" -> vm.panel = Panel.Adb
                        "/sh",
                        "/terminal" -> {
                            val ws = vm.chat.project.path.ifBlank { vm.workspacePath }
                            TerminalActivity.launch(context, ws, vm.activeDistroId)
                        }
                        "/find" -> {
                            vm.searchOpen = !vm.searchOpen
                            if (!vm.searchOpen) vm.searchQuery = ""
                        }
                        "/doctor" -> vm.panel = Panel.Doctor
                        "/diff" -> vm.panel = Panel.Diff
                        "/commit" ->
                            vm.send(
                                tr(
                                    en,
                                    "Проверь git status и git diff и сделай аккуратный коммит с понятным сообщением.",
                                    "Check git status and git diff and make a clean commit with a clear message.",
                                )
                            )
                        "/goal" -> vm.panel = Panel.Goal
                        "/skills" -> vm.panel = Panel.Skills
                        "/mcp" -> vm.panel = Panel.Mcp
                        "/notices" -> vm.panel = Panel.Notices
                        "/editor" -> vm.panel = Panel.Editor
                        "/prompt" -> vm.panel = Panel.Prompt
                        "/memory" -> vm.panel = Panel.Memory
                        "/rules" -> vm.panel = Panel.Rules
                        "/export" -> vm.panel = Panel.Export
                        "/tool-test" -> {
                            notice(
                                tr(
                                    en,
                                    "Запускаю --tool-test для ${vm.modelLabel}…",
                                    "Running --tool-test for ${vm.modelLabel}…",
                                )
                            )
                            scope.launch {
                                val res =
                                    runCatching { vm.androidAgent?.runToolTest() }
                                        .getOrNull()
                                notice(
                                    res?.second
                                        ?: tr(
                                            en,
                                            "Не удалось выполнить --tool-test",
                                            "Failed to run --tool-test",
                                        ),
                                    error = res?.first != true,
                                )
                            }
                        }
                        "/context" -> vm.panel = Panel.Context
                        "/usage" -> vm.panel = Panel.Usage
                        "/mode" ->
                            if (vm.sandboxInstalled) {
                                notice(
                                    tr(
                                        en,
                                        "В Linux-песочнице всегда полные права",
                                        "Full permissions are always active in Linux sandbox",
                                    )
                                )
                            } else vm.panel = Panel.Mode
                        "/tools" -> vm.panel = Panel.Tools
                        "/effort" -> vm.panel = Panel.Effort
                        "/agents" -> vm.panel = Panel.Agents
                        "/resume" -> scope.launch { drawer.open() }
                        "/safe" -> {
                            vm.safeMode = !vm.safeMode
                            vm.patchConfig { put("safeMode", vm.safeMode) }
                            notice(
                                if (vm.safeMode) tr(en, "Safe mode включён", "Safe mode enabled")
                                else tr(en, "Safe mode выключен", "Safe mode disabled")
                            )
                        }
                        "/verbose" -> {
                            vm.chat.verbose = !vm.chat.verbose
                            notice(
                                if (vm.chat.verbose) {
                                    tr(en, "Подробный вывод включён", "Verbose output enabled")
                                } else {
                                    tr(en, "Компактный вывод", "Compact output")
                                }
                            )
                        }
                        "/whatsnew" ->
                        notice(
                            tr(
                                en,
                                "FlashAgent Mobile ${context.getString(R.string.app_version)} · ${vm.activeDistroName} Linux и мультидистрибутивы",
                                "FlashAgent Mobile ${context.getString(R.string.app_version)} · ${vm.activeDistroName} Linux + multi-distro",
                            )
                        )
                        "/exit" -> (context as? android.app.Activity)?.moveTaskToBack(true)
                        "/clear" -> vm.open()
                        "/rewind" -> {
                            val target = vm.chat.turns.dropLast(1).lastOrNull() ?: vm.chat.turns.lastOrNull()
                            if (target != null) {
                                vm.forkFrom(target)
                                notice(tr(en, "Создана новая ветка", "New branch created"))
                            } else {
                                notice(
                                    tr(
                                        en,
                                        "В чате пока нет сообщений для ветвления.",
                                        "No messages to branch from yet.",
                                    )
                                )
                            }
                        }
                        "/compact" -> {
                            if (!vm.compactContext()) {
                                notice(tr(en, "Пока нечего сжимать.", "Nothing to compact yet."))
                            }
                        }
                        "/orchestrator" -> {
                            vm.settingsPage = "Orchestrator"
                            vm.panel = Panel.Settings
                        }
                        "/update",
                        "/channel" -> {
                            vm.settingsPage = "Updates"
                            vm.panel = Panel.Settings
                        }
                        "/regenerate" -> {
                            val last = vm.chat.turns.lastOrNull()
                            if (last != null && last.canRetry) vm.retry(last)
                            else {
                                notice(
                                    tr(
                                        en,
                                        "Нет ответа, который можно повторить без запуска действий.",
                                        "No response can be retried without re-running actions.",
                                    )
                                )
                            }
                        }
                        else ->
                            notice(
                                tr(
                                    en,
                                    "Команда недоступна. Введи /help",
                                    "Command unavailable. Type /help",
                                )
                            )
                    }
                }
            } else {
                tap()
                vm.send(raw)
            }
        }
        ModalNavigationDrawer(
            modifier = Modifier.semantics { if (vm.panel != null) hideFromAccessibility() },
            drawerState = drawer,
            drawerContent = { Chats(vm, drawer, tap) },
            scrimColor = Color.Black.copy(.58f),
        ) {
            var homeBackProgress by remember { mutableFloatStateOf(0f) }
            PredictiveBackHandler(enabled = drawer.isOpen && vm.panel == null) { progress ->
                try {
                    progress.collect {}
                    drawer.close()
                } catch (_: CancellationException) {
                    drawer.open()
                }
            }
            PredictiveBackHandler(enabled = !home && vm.panel == null && drawer.isClosed) { progress ->
                try {
                    progress.collect { ev -> homeBackProgress = ev.progress.coerceIn(0f, 1f) }
                    homeBackProgress = 0f
                    vm.open()
                } catch (_: CancellationException) {
                    homeBackProgress = 0f
                }
            }
            val density = LocalDensity.current
            var headerHeightPx by remember { mutableIntStateOf(0) }
            var bottomHeightPx by remember { mutableIntStateOf(0) }
            val topInset = with(density) { headerHeightPx.toDp() }.coerceAtLeast(52.dp)
            val bottomInset = with(density) { bottomHeightPx.toDp() }.coerceAtLeast(108.dp)

            Box(
                Modifier.fillMaxSize()
                    .graphicsLayer {
                        val s = 1f - homeBackProgress * 0.06f
                        scaleX = s
                        scaleY = s
                        translationX = homeBackProgress * 36.dp.toPx()
                        alpha = 1f - homeBackProgress * 0.14f
                    }
                    .windowInsetsPadding(
                        WindowInsets.safeDrawing.only(
                            WindowInsetsSides.Top + WindowInsetsSides.Horizontal
                        )
                    )
                    .imePadding()
            ) {
                AnimatedContent(
                    home,
                    Modifier.fillMaxSize(),
                    transitionSpec = {
                        (fadeIn(tween(240)) + slideInVertically { it / 24 }) togetherWith
                            (fadeOut(tween(170)) + scaleOut(tween(180), targetScale = .88f))
                    },
                    label = "Main",
                ) { isHome ->
                    if (isHome) {
                        Box(Modifier.fillMaxSize().padding(top = topInset, bottom = bottomInset)) {
                            Welcome(vm, tap, show)
                        }
                    } else {
                        key(vm.chat) {
                            Conversation(
                                vm = vm,
                                send = send,
                                tap = tap,
                                topInset = topInset,
                                bottomInset = bottomInset,
                            )
                        }
                    }
                }

                // Floating top header with soft gradient scrim so scrolling chat dissolves smoothly beneath it
                Box(
                    Modifier.align(Alignment.TopCenter)
                        .fillMaxWidth()
                        .background(
                            Brush.verticalGradient(
                                0f to bg,
                                0.72f to bg.copy(alpha = 0.94f),
                                1f to bg.copy(alpha = 0f),
                            )
                        )
                        .onSizeChanged { headerHeightPx = it.height }
                        .padding(bottom = 10.dp)
                ) {
                    ThreadHeader(vm, show, tap) { scope.launch { drawer.open() } }
                }

                // Floating bottom composer dock with soft gradient veil so content glides cleanly under it
                Column(
                    Modifier.align(Alignment.BottomCenter)
                        .fillMaxWidth()
                        .background(
                            Brush.verticalGradient(
                                0f to bg.copy(alpha = 0f),
                                0.24f to bg.copy(alpha = 0.92f),
                                1f to bg,
                            )
                        )
                        .onSizeChanged { bottomHeightPx = it.height }
                        .padding(top = 12.dp)
                ) {
                    if (vm.active == null && !vm.compacting) {
                        Box(Modifier.padding(horizontal = 12.dp)) {
                            CommandShelf(vm.chat.draft, vm.commands, send)
                        }
                    }
                    ComposeBar(vm, show, send, tap)
                }
            }
        }
        if (vm.panel != null) Picker(vm, tap, send)
    }
}

@Composable
fun Branch() {
    val strokeColor = muted
    Canvas(Modifier.size(15.dp)) {
        val unit = size.width / 16
        val a = Offset(4 * unit, 3 * unit)
        val b = Offset(4 * unit, 13 * unit)
        val c = Offset(12 * unit, 4 * unit)
        val w = 1.45f * unit
        listOf(a, b, c).forEach { drawCircle(strokeColor, 1.9f * unit, it, style = Stroke(w)) }
        drawLine(strokeColor, a + Offset(0f, 2 * unit), b - Offset(0f, 2 * unit), w)
        val curve =
            Path().apply {
                moveTo(4 * unit, 11 * unit)
                cubicTo(4 * unit, 7 * unit, 12 * unit, 11 * unit, 12 * unit, 6 * unit)
            }
        drawPath(curve, strokeColor, style = Stroke(w))
    }
}
