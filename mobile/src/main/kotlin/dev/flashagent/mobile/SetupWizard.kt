package dev.flashagent.mobile

import androidx.activity.compose.PredictiveBackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.ui.graphics.graphicsLayer
import kotlinx.coroutines.CancellationException
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowForward
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin
import kotlinx.coroutines.launch

@Composable
private fun OnboardingBackdrop(motion: Boolean) {
    // Calm, clean architectural canvas — no floating neon orbs or dot-mesh slop.
    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background))
}

@Composable
private fun OnboardingProgress(
    step: Int,
    total: Int,
    showClose: Boolean,
    en: Boolean,
    onBack: (() -> Unit)?,
    onClose: () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().padding(top = 10.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        if (onBack != null) {
            IconButton(onClick = onBack, modifier = Modifier.size(34.dp)) {
                Icon(Icons.Rounded.ChevronLeft, tr(en, "Назад", "Back"), Modifier.size(21.dp), ink)
            }
        } else {
            Spacer(Modifier.size(34.dp))
        }

        Row(
            Modifier.weight(1f),
            horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            for (i in 0 until total) {
                val active = i == step
                val done = i < step
                val width by animateDpAsState(
                    targetValue = if (active) 28.dp else 10.dp,
                    animationSpec = spring(dampingRatio = 0.72f, stiffness = 380f),
                    label = "StepPillW",
                )
                val color by animateColorAsState(
                    when {
                        active -> accent
                        done -> accent.copy(0.45f)
                        else -> strongEdge.copy(0.55f)
                    },
                    label = "StepPillC",
                )
                Box(Modifier.width(width).height(4.dp).clip(CircleShape).background(color))
            }
        }

        if (showClose) {
            IconButton(onClick = onClose, modifier = Modifier.size(34.dp)) {
                Icon(Icons.Rounded.Close, tr(en, "Закрыть", "Close"), Modifier.size(19.dp), muted)
            }
        } else {
            Spacer(Modifier.size(34.dp))
        }
    }
}

@Composable
internal fun PermissionsChecklist(
    en: Boolean,
    haptics: Boolean,
    onStatusChanged: (PermissionStatus) -> Unit = {},
    compact: Boolean = false,
) {
    val context = LocalContext.current
    val haptic = LocalHapticFeedback.current
    val lifecycleOwner = LocalLifecycleOwner.current
    var status by remember { mutableStateOf(PermissionsHelper.status(context)) }
    var awaitingFilesReturn by remember { mutableStateOf(false) }

    fun refresh() {
        val next = PermissionsHelper.status(context)
        if (next.grantedCount > status.grantedCount && haptics) {
            haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
        }
        status = next
        onStatusChanged(next)
    }

    LaunchedEffect(Unit) { onStatusChanged(status) }

    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                awaitingFilesReturn = false
                refresh()
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    val runtimeLauncher =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
            refresh()
            if (awaitingFilesReturn && !PermissionsHelper.status(context).files) {
                PermissionsHelper.openAllFilesSettings(context)
            } else {
                awaitingFilesReturn = false
            }
        }

    fun requestSingle(type: String) {
        if (haptics) haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
        when (type) {
            "files" -> {
                if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.R) {
                    PermissionsHelper.openAllFilesSettings(context)
                } else {
                    runtimeLauncher.launch(
                        arrayOf(
                            android.Manifest.permission.READ_EXTERNAL_STORAGE,
                            android.Manifest.permission.WRITE_EXTERNAL_STORAGE,
                        )
                    )
                }
            }
            "mic" -> runtimeLauncher.launch(arrayOf(android.Manifest.permission.RECORD_AUDIO))
            "notif" -> {
                if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.TIRAMISU) {
                    runtimeLauncher.launch(arrayOf(android.Manifest.permission.POST_NOTIFICATIONS))
                }
            }
            "battery" -> PermissionsHelper.requestIgnoreBatteryOptimizations(context)
        }
    }

    fun requestAll() {
        if (haptics) haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
        val runtime = PermissionsHelper.missingRuntimePermissions(context)
        val needFilesSettings =
            android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.R && !status.files
        if (runtime.isNotEmpty()) {
            awaitingFilesReturn = needFilesSettings
            runtimeLauncher.launch(runtime)
        } else if (needFilesSettings) {
            PermissionsHelper.openAllFilesSettings(context)
        }
    }

    val batteryUnrestricted =
        remember(status) { PermissionsHelper.isBatteryUnrestricted(context) }

    Column(verticalArrangement = Arrangement.spacedBy(if (compact) 8.dp else 10.dp)) {
        PermissionCard(
            icon = Icons.Rounded.FolderOpen,
            title = tr(en, "Доступ к файлам", "All files access"),
            description =
                tr(
                    en,
                    "Чтение и редактирование проектов в ~/... и работа Linux proot.",
                    "Read and edit projects inside ~/... and mount them in Linux proot.",
                ),
            granted = status.files,
            en = en,
            onClick = { if (!status.files) requestSingle("files") },
        )
        PermissionCard(
            icon = Icons.Rounded.Mic,
            title = tr(en, "Микрофон", "Microphone"),
            description =
                tr(
                    en,
                    "Встроенный голосовой ввод и локальный Whisper.",
                    "Inline voice dictation and local Whisper transcription.",
                ),
            granted = status.mic,
            en = en,
            onClick = { if (!status.mic) requestSingle("mic") },
        )
        PermissionCard(
            icon = Icons.Rounded.NotificationsActive,
            title = tr(en, "Уведомления", "Notifications"),
            description =
                tr(
                    en,
                    "Фоновая работа агента, готовность ответа и запросы подтверждений.",
                    "Background agent status, completion alerts and approval prompts.",
                ),
            granted = status.notifications,
            en = en,
            onClick = { if (!status.notifications) requestSingle("notif") },
        )
        PermissionCard(
            icon = Icons.Rounded.Bolt,
            title = tr(en, "Работа в фоне без ограничений", "Unrestricted background"),
            description =
                tr(
                    en,
                    "Отключает сон Android Doze для долгих задач, сборок и оркестратора.",
                    "Prevents Android Doze from killing long agent runs, builds and orchestrator loops.",
                ),
            granted = batteryUnrestricted,
            en = en,
            onClick = { if (!batteryUnrestricted) requestSingle("battery") },
        )

        if (!status.allGranted) {
            Spacer(Modifier.height(if (compact) 2.dp else 4.dp))
            FlashButton(
                text = tr(en, "Выдать все разрешения", "Grant all permissions"),
                icon = Icons.Rounded.VerifiedUser,
                modifier = Modifier.fillMaxWidth(),
                onClick = { requestAll() },
            )
        }
    }
}

@Composable
private fun PermissionCard(
    icon: ImageVector,
    title: String,
    description: String,
    granted: Boolean,
    en: Boolean,
    onClick: () -> Unit,
) {
    val border by animateColorAsState(if (granted) mint.copy(0.45f) else edge, label = "PermBorder")
    val tint by animateColorAsState(if (granted) mint else accent, label = "PermTint")
    FlashCard(
        highlighted = granted,
        backgroundColor = if (granted) mint.copy(if (lightMode) 0.06f else 0.08f) else panel.copy(0.92f),
        borderColor = border,
        radius = 16.dp,
        onClick = if (granted) null else onClick,
    ) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 13.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Box(
                Modifier.size(38.dp)
                    .clip(RoundedCornerShape(11.dp))
                    .background(tint.copy(if (lightMode) 0.11f else 0.14f))
                    .border(0.8.dp, tint.copy(0.28f), RoundedCornerShape(11.dp)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(if (granted) Icons.Rounded.Check else icon, null, Modifier.size(19.dp), tint)
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(title, fontSize = 14.5.sp, fontWeight = FontWeight.SemiBold, color = ink)
                Text(description, fontSize = 12.sp, color = muted, lineHeight = 16.sp)
            }
            FlashBadge(
                text = if (granted) tr(en, "выдано", "granted") else tr(en, "выдать", "allow"),
                tint = if (granted) mint else accent,
            )
        }
    }
}

@Composable
internal fun PermissionsSheetContent(vm: Demo, en: Boolean, onDone: () -> Unit) {
    var status by remember { mutableStateOf(PermissionStatus(false, false, false)) }
    Column(
        Modifier.fillMaxWidth().padding(start = 18.dp, end = 18.dp, bottom = 14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            tr(en, "Разрешения FlashAgent", "FlashAgent permissions"),
            fontSize = 20.sp,
            fontWeight = FontWeight.SemiBold,
            letterSpacing = (-0.4).sp,
            color = ink,
        )
        Text(
            tr(
                en,
                "Чтобы FlashAgent работал без лишних всплывающих окон, разреши доступ к файлам, микрофону и уведомлениям.",
                "Grant files, microphone and notifications once so FlashAgent works seamlessly without repeated prompts.",
            ),
            fontSize = 13.sp,
            color = muted,
            lineHeight = 18.sp,
        )
        PermissionsChecklist(
            en = en,
            haptics = vm.haptics,
            compact = true,
            onStatusChanged = { status = it },
        )
        FlashButton(
            text =
                if (status.allGranted) tr(en, "Готово", "Done")
                else tr(en, "Позже", "Not now"),
            primary = status.allGranted,
            modifier = Modifier.fillMaxWidth(),
            onClick = onDone,
        )
    }
}

@Composable
internal fun SetupWizard(vm: Demo, onDone: () -> Unit) {
    val presets = vm.presets
    val en = LocalEnglish.current
    val context = LocalContext.current
    val systemDark = isSystemInDarkTheme()
    val isDarkNow =
        when (vm.theme) {
            ThemeMode.Dark -> true
            ThemeMode.Light -> false
            ThemeMode.System -> systemDark
        }
    // 0: Welcome, 1: Permissions, 2: Provider list, 3: Connect editor
    var step by remember { mutableIntStateOf(0) }
    var showLocal by remember { mutableStateOf(false) }
    var selectedPreset by remember { mutableStateOf<BackendPresetInfo?>(null) }
    var permStatus by remember { mutableStateOf(PermissionsHelper.status(context)) }

    var stepBackProgress by remember { mutableFloatStateOf(0f) }
    PredictiveBackHandler(enabled = step > 0 || vm.forceWizard) { progress ->
        try {
            progress.collect { ev -> stepBackProgress = ev.progress.coerceIn(0f, 1f) }
            stepBackProgress = 0f
            if (step > 0) step--
            else if (vm.forceWizard) vm.forceWizard = false
        } catch (_: CancellationException) {
            stepBackProgress = 0f
        }
    }

    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background, contentColor = ink) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
            OnboardingBackdrop(motion = vm.motion)

            Column(
                Modifier.fillMaxSize()
                    .widthIn(max = 520.dp)
                    .safeDrawingPadding()
                    .imePadding()
                    .padding(horizontal = 20.dp),
            ) {
                OnboardingProgress(
                    step = step,
                    total = 4,
                    showClose = vm.forceWizard,
                    en = en,
                    onBack = if (step > 0) ({ step-- }) else null,
                    onClose = { vm.forceWizard = false },
                )

                AnimatedContent(
                    targetState = step,
                    modifier =
                        Modifier.weight(1f).graphicsLayer {
                            val s = 1f - stepBackProgress * 0.045f
                            scaleX = s
                            scaleY = s
                            translationX = stepBackProgress * 30.dp.toPx()
                            alpha = 1f - stepBackProgress * 0.14f
                        },
                    transitionSpec = {
                        val dir = if (targetState > initialState) 1 else -1
                        (fadeIn(tween(240)) + slideInHorizontally(tween(260)) { dir * it / 5 }) togetherWith
                            (fadeOut(tween(150)) + slideOutHorizontally(tween(180)) { -dir * it / 6 })
                    },
                    label = "OnboardStep",
                ) { currentStep ->
                    when (currentStep) {
                        0 -> {
                            val step0Scroll = rememberScrollState()
                            Column(
                                Modifier.fillMaxSize().padding(bottom = 18.dp),
                                horizontalAlignment = Alignment.CenterHorizontally,
                            ) {
                                Column(
                                    Modifier.weight(1f)
                                        .verticalFadeMask(
                                            topFade = 20.dp,
                                            bottomFade = 28.dp,
                                            showTop = step0Scroll.canScrollBackward,
                                            showBottom = step0Scroll.canScrollForward,
                                        )
                                        .verticalScroll(step0Scroll)
                                        .padding(vertical = 12.dp),
                                    horizontalAlignment = Alignment.CenterHorizontally,
                                    verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
                                ) {
                                    Mascot(vm, onTap = {})

                                    Column(
                                        horizontalAlignment = Alignment.CenterHorizontally,
                                        verticalArrangement = Arrangement.spacedBy(8.dp),
                                    ) {
                                        Row(
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                                        ) {
                                            Text(
                                                "FlashAgent",
                                                fontSize = 31.sp,
                                                fontWeight = FontWeight.SemiBold,
                                                letterSpacing = (-0.9).sp,
                                                color = ink,
                                            )
                                            FlashBadge(androidx.compose.ui.res.stringResource(R.string.app_version), accent)
                                        }
                                        Text(
                                            tr(
                                                en,
                                                "Нативный coding-агент на телефоне.\nRust-ядро, Linux-песочница и голос.",
                                                "A native coding agent in your pocket.\nRust core, Linux sandbox and voice.",
                                            ),
                                            fontSize = 14.5.sp,
                                            color = muted,
                                            textAlign = TextAlign.Center,
                                            lineHeight = 21.sp,
                                        )
                                    }

                                    Row(
                                        horizontalArrangement = Arrangement.spacedBy(7.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        FlashBadge(tr(en, "Ядро Rust", "Rust core"), accent)
                                        FlashBadge(tr(en, "Linux-песочница", "proot Linux"), mint)
                                        FlashBadge(tr(en, "MCP · Голос", "MCP · Voice"), lilac)
                                    }

                                    FlashCard(
                                        backgroundColor = panel,
                                        radius = 18.dp,
                                    ) {
                                        Column(
                                            Modifier.fillMaxWidth().padding(14.dp),
                                            verticalArrangement = Arrangement.spacedBy(11.dp),
                                        ) {
                                            FlashSegment(
                                                options =
                                                    listOf(
                                                        "auto" to tr(en, "Система", "System"),
                                                        "ru" to "Русский",
                                                        "en" to "English",
                                                    ),
                                                selected = vm.languageMode,
                                                onSelect = { vm.languageMode = it },
                                            )
                                            Row(
                                                Modifier.fillMaxWidth(),
                                                horizontalArrangement = Arrangement.SpaceBetween,
                                                verticalAlignment = Alignment.CenterVertically,
                                            ) {
                                                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                                    accents.forEachIndexed { i, c ->
                                                        val active = vm.accent == i
                                                        Box(
                                                            Modifier.size(28.dp)
                                                                .springPress(.86f)
                                                                .clip(CircleShape)
                                                                .background(c)
                                                                .then(
                                                                    if (active) Modifier.border(2.dp, ink, CircleShape)
                                                                    else Modifier.border(1.dp, edge, CircleShape)
                                                                )
                                                                .clickable { vm.accent = i },
                                                            contentAlignment = Alignment.Center,
                                                        ) {
                                                            if (active) {
                                                                Icon(
                                                                    Icons.Rounded.Check,
                                                                    null,
                                                                    Modifier.size(14.dp),
                                                                    Color.Black.copy(0.75f),
                                                                )
                                                            }
                                                        }
                                                    }
                                                }
                                                FlashPill(
                                                    label = if (isDarkNow) tr(en, "Тёмная", "Dark") else tr(en, "Светлая", "Light"),
                                                    icon = if (isDarkNow) Icons.Rounded.DarkMode else Icons.Rounded.LightMode,
                                                    onClick = {
                                                        vm.theme = if (isDarkNow) ThemeMode.Light else ThemeMode.Dark
                                                    },
                                                )
                                            }
                                        }
                                    }
                                }

                                Spacer(Modifier.height(14.dp))
                                FlashButton(
                                    text = tr(en, "Начать настройку", "Get started"),
                                    icon = Icons.AutoMirrored.Rounded.ArrowForward,
                                    modifier = Modifier.fillMaxWidth(),
                                    onClick = {
                                        permStatus = PermissionsHelper.status(context)
                                        step = 1
                                    },
                                )
                            }
                        }

                        1 -> {
                            val step1Scroll = rememberScrollState()
                            Column(
                                Modifier.fillMaxSize().padding(bottom = 18.dp),
                                verticalArrangement = Arrangement.spacedBy(14.dp),
                            ) {
                                Column(
                                    Modifier.weight(1f)
                                        .verticalFadeMask(
                                            topFade = 18.dp,
                                            bottomFade = 26.dp,
                                            showTop = step1Scroll.canScrollBackward,
                                            showBottom = step1Scroll.canScrollForward,
                                        )
                                        .verticalScroll(step1Scroll)
                                        .padding(top = 12.dp, bottom = 10.dp),
                                    verticalArrangement = Arrangement.spacedBy(14.dp),
                                ) {
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                                    ) {
                                        Box(
                                            Modifier.size(42.dp)
                                                .clip(RoundedCornerShape(13.dp))
                                                .background(accent.copy(if (lightMode) 0.12f else 0.15f))
                                                .border(0.8.dp, accent.copy(0.32f), RoundedCornerShape(13.dp)),
                                            contentAlignment = Alignment.Center,
                                        ) {
                                            Icon(Icons.Rounded.Security, null, Modifier.size(21.dp), accent)
                                        }
                                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                            Row(
                                                verticalAlignment = Alignment.CenterVertically,
                                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                            ) {
                                                Text(
                                                    tr(en, "Разрешения", "Permissions"),
                                                    fontSize = 23.sp,
                                                    fontWeight = FontWeight.SemiBold,
                                                    letterSpacing = (-0.5).sp,
                                                    color = ink,
                                                )
                                                FlashBadge(
                                                    "${permStatus.grantedCount}/${permStatus.totalCount}",
                                                    if (permStatus.allGranted) mint else accent,
                                                )
                                            }
                                            Text(
                                                tr(
                                                    en,
                                                    "Настрой один раз — без лишних окон позже.",
                                                    "Set up once — no repeated popups later.",
                                                ),
                                                fontSize = 13.sp,
                                                color = muted,
                                            )
                                        }
                                    }

                                    PermissionsChecklist(
                                        en = en,
                                        haptics = vm.haptics,
                                        onStatusChanged = { permStatus = it },
                                    )
                                }

                                Column(
                                    verticalArrangement = Arrangement.spacedBy(8.dp),
                                    horizontalAlignment = Alignment.CenterHorizontally,
                                ) {
                                    FlashButton(
                                        text =
                                            if (permStatus.allGranted) tr(en, "Всё готово · Далее", "All set · Continue")
                                            else tr(en, "Продолжить", "Continue"),
                                        primary = permStatus.allGranted,
                                        icon = Icons.AutoMirrored.Rounded.ArrowForward,
                                        modifier = Modifier.fillMaxWidth(),
                                        onClick = { step = 2 },
                                    )
                                }
                            }
                        }

                        2 -> {
                            val step2Scroll = rememberScrollState()
                            Column(
                                Modifier.fillMaxSize()
                                    .verticalFadeMask(
                                        topFade = 20.dp,
                                        bottomFade = 28.dp,
                                        showTop = step2Scroll.canScrollBackward,
                                        showBottom = step2Scroll.canScrollForward,
                                    )
                                    .verticalScroll(step2Scroll)
                                    .padding(top = 10.dp, bottom = 28.dp),
                                verticalArrangement = Arrangement.spacedBy(14.dp),
                            ) {
                                Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                                    Text(
                                        tr(en, "Выбери провайдера", "Choose a provider"),
                                        fontSize = 23.sp,
                                        fontWeight = FontWeight.SemiBold,
                                        letterSpacing = (-0.5).sp,
                                        color = ink,
                                    )
                                    Text(
                                        tr(
                                            en,
                                            "Облачный API или свой локальный сервер (Ollama, LM Studio, llama.cpp).",
                                            "Cloud API or your local server (Ollama, LM Studio, llama.cpp).",
                                        ),
                                        fontSize = 13.sp,
                                        color = muted,
                                        lineHeight = 18.sp,
                                    )
                                }

                                FlashSegment(
                                    options =
                                        listOf(
                                            false to tr(en, "Облачные API", "Cloud APIs"),
                                            true to tr(en, "Локальные серверы", "Local servers"),
                                        ),
                                    selected = showLocal,
                                    onSelect = { showLocal = it },
                                )

                                val filtered =
                                    remember(presets, showLocal) { presets.filter { it.local == showLocal } }
                                if (filtered.isEmpty()) {
                                    Box(
                                        Modifier.fillMaxWidth().padding(vertical = 36.dp),
                                        contentAlignment = Alignment.Center,
                                    ) {
                                        CircularProgressIndicator(
                                            Modifier.size(22.dp),
                                            strokeWidth = 2.dp,
                                            color = accent,
                                        )
                                    }
                                } else {
                                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                        filtered.forEach { preset ->
                                            PresetCard(preset) {
                                                selectedPreset = preset
                                                step = 3
                                            }
                                        }
                                        Spacer(Modifier.height(4.dp))
                                        FlashButton(
                                            text = tr(en, "Свой адрес API (Custom)", "Custom API endpoint"),
                                            primary = false,
                                            icon = Icons.Rounded.Tune,
                                            modifier = Modifier.fillMaxWidth(),
                                            onClick = {
                                                selectedPreset =
                                                    BackendPresetInfo(
                                                        name = "Custom",
                                                        protocol = "openai",
                                                        url = "https://",
                                                        description =
                                                            tr(
                                                                en,
                                                                "Произвольный OpenAI / Anthropic / Gemini / Ollama endpoint",
                                                                "Any OpenAI / Anthropic / Gemini / Ollama endpoint",
                                                            ),
                                                        local = showLocal,
                                                    )
                                                step = 3
                                            },
                                        )
                                    }
                                }
                            }
                        }

                        else -> {
                            val p = selectedPreset
                            val step3Scroll = rememberScrollState()
                            Column(
                                Modifier.fillMaxSize()
                                    .verticalFadeMask(
                                        topFade = 20.dp,
                                        bottomFade = 28.dp,
                                        showTop = step3Scroll.canScrollBackward,
                                        showBottom = step3Scroll.canScrollForward,
                                    )
                                    .verticalScroll(step3Scroll)
                                    .padding(top = 10.dp, bottom = 28.dp),
                                verticalArrangement = Arrangement.spacedBy(12.dp),
                            ) {
                                Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                                    Text(
                                        p?.name ?: tr(en, "Подключение", "Connect"),
                                        fontSize = 23.sp,
                                        fontWeight = FontWeight.SemiBold,
                                        letterSpacing = (-0.5).sp,
                                        color = ink,
                                    )
                                    p?.description?.takeIf { it.isNotBlank() }?.let {
                                        Text(it, fontSize = 13.sp, color = muted, lineHeight = 18.sp)
                                    }
                                }
                                ProviderEditor(
                                    vm = vm,
                                    initial =
                                        p?.let {
                                            SavedProvider(
                                                name = it.name,
                                                protocol = it.protocol,
                                                url = it.url,
                                                model = "",
                                                hasKey = false,
                                                userAgent = it.userAgent,
                                                active = false,
                                            )
                                        },
                                    showPresetPicker = false,
                                    submitLabel = tr(en, "Запустить FlashAgent", "Launch FlashAgent"),
                                    onSaved = onDone,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun PresetCard(preset: BackendPresetInfo, onClick: () -> Unit) {
    FlashCard(radius = 14.dp, onClick = onClick) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 13.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Box(
                Modifier.size(34.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(elevated)
                    .border(1.dp, edge, RoundedCornerShape(10.dp)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    if (preset.local) Icons.Rounded.Dns else Icons.Rounded.Cloud,
                    null,
                    Modifier.size(17.dp),
                    tint = if (preset.local) mint else accent,
                )
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(7.dp),
                ) {
                    Text(
                        preset.name,
                        fontWeight = FontWeight.Medium,
                        fontSize = 14.5.sp,
                        color = ink,
                    )
                    FlashBadge(preset.protocol, muted)
                }
                Text(
                    preset.description,
                    fontSize = 12.sp,
                    color = muted,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    lineHeight = 16.sp,
                )
            }
            Icon(Icons.Rounded.ChevronRight, null, Modifier.size(18.dp), muted.copy(0.65f))
        }
    }
}

@Composable
internal fun ModelPickerSheet(vm: Demo, close: () -> Unit) {
    val agent = vm.androidAgent ?: return
    val en = LocalEnglish.current
    val savedProviders = vm.config?.providers.orEmpty()
    val activeProvName = vm.activeConnection?.provider.orEmpty()
    var selectedProvName by remember(activeProvName) {
        mutableStateOf(activeProvName.ifBlank { savedProviders.firstOrNull()?.name.orEmpty() })
    }
    val selectedProvider =
        savedProviders.firstOrNull { it.name.equals(selectedProvName, ignoreCase = true) }
    val activeConn = vm.activeConnection
    val browseProtocol = selectedProvider?.protocol ?: activeConn?.protocol.orEmpty()
    val browseUrl = selectedProvider?.url ?: activeConn?.url.orEmpty()
    val browseUserAgent = selectedProvider?.userAgent ?: activeConn?.userAgent.orEmpty()
    val browseKey =
        if (selectedProvider == null || selectedProvider.name.equals(activeProvName, ignoreCase = true)) {
            activeConn?.key.orEmpty()
        } else ""
    val browseName = selectedProvider?.name ?: activeProvName

    val scope = rememberCoroutineScope()
    var query by remember { mutableStateOf("") }
    var manualModel by remember { mutableStateOf("") }
    var loading by remember { mutableStateOf(false) }
    var models by remember(browseName) {
        mutableStateOf(vm.discoveredModels[browseName].orEmpty())
    }
    var error by remember { mutableStateOf<String?>(null) }
    var note by remember { mutableStateOf<String?>(null) }
    var retryTick by remember { mutableIntStateOf(0) }

    LaunchedEffect(browseUrl, browseName, retryTick) {
        if (browseUrl.isBlank()) {
            loading = false
            return@LaunchedEffect
        }
        val cached = vm.discoveredModels[browseName].orEmpty()
        if (cached.isNotEmpty()) models = cached
        loading = cached.isEmpty() || retryTick > 0
        error = null
        note = null
        try {
            val res = agent.discover(browseProtocol, browseUrl, browseKey, browseUserAgent, browseName)
            models = res.models
            vm.discoveredModels[browseName] = res.models
            res.models.forEach { vm.registerModelDisplayName(it.id, it.displayName) }
            if (res.models.isEmpty() && res.reachableWithoutListing) {
                note =
                    tr(
                        en,
                        "Сервер не отдаёт список моделей — введи имя модели вручную ниже.",
                        "Server does not list models — enter a model ID manually below.",
                    )
            } else if (res.models.isEmpty()) {
                note =
                    tr(
                        en,
                        "Список моделей пуст. Введи имя вручную или проверь сервер.",
                        "Model list is empty. Enter a model ID manually or check the server.",
                    )
            }
        } catch (e: Exception) {
            if (models.isEmpty()) {
                error = e.message ?: tr(en, "Не удалось получить список моделей.", "Failed to fetch models.")
            }
        } finally {
            loading = false
        }
    }

    fun pickModel(id: String) {
        val clean = id.trim()
        if (clean.isEmpty()) return
        scope.launch {
            runCatching {
                val updated =
                    agent.configSetActive(
                        provider = browseName.ifBlank { activeConn?.provider },
                        model = clean,
                        safeMode = vm.safeMode,
                    )
                vm.applyConfig(updated)
                if (!vm.config?.activeOrchestrator.isNullOrBlank()) {
                    vm.applyConfig(agent.configPatch(org.json.JSONObject().put("activeOrchestrator", "")))
                }
                close()
            }.onFailure { error = it.message ?: tr(en, "Не удалось выбрать модель.", "Failed to select model.") }
        }
    }

    val orchPresets = vm.config?.orchestratorPresets.orEmpty()
    val activeOrch = vm.config?.activeOrchestrator.orEmpty()

    Column(verticalArrangement = Arrangement.spacedBy(11.dp)) {
        // Orchestrator profiles at the VERY TOP of the model list (no extra mentions elsewhere)
        if (orchPresets.isNotEmpty() && query.isBlank()) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                orchPresets.forEach { preset ->
                    val selected = activeOrch.equals(preset.name, ignoreCase = true)
                    FlashCard(
                        highlighted = selected,
                        backgroundColor = if (selected) accent.copy(if (lightMode) 0.08f else 0.11f) else elevated,
                        radius = 14.dp,
                        onClick = {
                            scope.launch {
                                runCatching {
                                    vm.applyConfig(
                                        agent.configPatch(
                                            org.json.JSONObject().put("activeOrchestrator", preset.name)
                                        )
                                    )
                                    close()
                                }
                            }
                        },
                    ) {
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 13.dp, vertical = 11.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Icon(
                                Icons.Rounded.Hub,
                                null,
                                Modifier.size(18.dp),
                                if (selected) accent else lilac,
                            )
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                Text(
                                    preset.name,
                                    fontSize = 14.sp,
                                    fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                                    color = if (selected) accent else ink,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                Text(
                                    "${vm.displayModelName(preset.plannerModel)} → ${vm.displayModelName(preset.executorModel)}",
                                    fontSize = 11.5.sp,
                                    color = muted,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            if (selected) {
                                Icon(Icons.Rounded.Check, null, Modifier.size(18.dp), accent)
                            }
                        }
                    }
                }
            }
            HorizontalDivider(color = edge)
        }

        // Provider quick-switch pill strip with horizontal edge fades
        if (savedProviders.isNotEmpty()) {
            val provScroll = rememberScrollState()
            Row(
                Modifier.fillMaxWidth()
                    .horizontalFadeMask(
                        leftFade = 18.dp,
                        rightFade = 24.dp,
                        showLeft = provScroll.canScrollBackward,
                        showRight = provScroll.canScrollForward,
                    )
                    .horizontalScroll(provScroll),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                savedProviders.forEach { p ->
                    FlashPill(
                        label = p.name,
                        selected = p.name.equals(browseName, ignoreCase = true),
                        onClick = {
                            selectedProvName = p.name
                            query = ""
                            retryTick = 0
                        },
                    )
                }
                FlashPill(
                    label = "+",
                    icon = Icons.Rounded.Tune,
                    onClick = { vm.panel = Panel.Providers },
                )
            }
        } else {
            FlashCard(backgroundColor = elevated, radius = 14.dp) {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 13.dp, vertical = 11.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Icon(Icons.Rounded.Cloud, null, Modifier.size(18.dp), accent)
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
                        Text(vm.providerName, fontWeight = FontWeight.Medium, fontSize = 14.sp, color = ink)
                        Text(
                            "$browseProtocol · $browseUrl",
                            fontSize = 11.sp,
                            fontFamily = FontFamily.Monospace,
                            color = muted,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    FlashPill(label = tr(en, "Провайдеры", "Providers")) { vm.panel = Panel.Providers }
                }
            }
        }

        if (models.size > 5) {
            FlashField(
                value = query,
                onValueChange = { query = it },
                placeholder = tr(en, "Поиск модели (${models.size})…", "Search models (${models.size})…"),
                leadingIcon = Icons.Rounded.Search,
                mono = true,
            )
        }

        when {
            loading -> {
                Row(
                    Modifier.fillMaxWidth().padding(vertical = 22.dp),
                    horizontalArrangement = Arrangement.Center,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp, color = accent)
                    Spacer(Modifier.width(10.dp))
                    Text(
                        tr(en, "Запрашиваю модели у $browseName…", "Fetching models from $browseName…"),
                        color = muted,
                        fontSize = 13.sp,
                    )
                }
            }
            error != null -> {
                FlashCard(
                    backgroundColor = MaterialTheme.colorScheme.error.copy(0.08f),
                    borderColor = MaterialTheme.colorScheme.error.copy(0.32f),
                    radius = 14.dp,
                ) {
                    Text(
                        error!!,
                        Modifier.padding(13.dp),
                        color = MaterialTheme.colorScheme.error,
                        fontSize = 13.sp,
                        lineHeight = 18.sp,
                    )
                }
                FlashButton(
                    text = tr(en, "Повторить запрос", "Retry"),
                    primary = false,
                    icon = Icons.Rounded.Refresh,
                    modifier = Modifier.fillMaxWidth(),
                    onClick = { retryTick++ },
                )
            }
            else -> {
                note?.let { Text(it, color = muted, fontSize = 13.sp, lineHeight = 18.sp) }
                val filtered =
                    remember(models, query) {
                        if (query.isBlank()) models
                        else {
                            val q = query.trim()
                            models.filter {
                                it.id.contains(q, ignoreCase = true) ||
                                    it.displayName.contains(q, ignoreCase = true)
                            }
                        }
                    }
                Column(verticalArrangement = Arrangement.spacedBy(7.dp)) {
                    filtered.take(40).forEach { m ->
                        val active =
                            activeOrch.isBlank() &&
                                browseName.equals(activeProvName, ignoreCase = true) &&
                                m.id == vm.modelName
                        ModelRowCard(m, active) { pickModel(m.id) }
                    }
                    if (filtered.size > 40) {
                        Text(
                            tr(
                                en,
                                "Показаны первые 40 из ${filtered.size} — уточни поиск.",
                                "Showing first 40 of ${filtered.size} — narrow your search.",
                            ),
                            fontSize = 12.sp,
                            color = muted,
                            modifier = Modifier.padding(horizontal = 4.dp),
                        )
                    }
                }
            }
        }

        HorizontalDivider(color = edge)
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.Bottom,
        ) {
            FlashField(
                value = manualModel,
                onValueChange = { manualModel = it },
                label = tr(en, "Ввести модель вручную", "Enter model manually"),
                placeholder = "deepseek-v4.1-flash",
                mono = true,
                modifier = Modifier.weight(1f),
            )
            FlashButton(
                text = "OK",
                enabled = manualModel.isNotBlank(),
                onClick = { pickModel(manualModel) },
            )
        }
    }
}

@Composable
private fun ModelRowCard(
    m: DiscoveredModelInfo,
    active: Boolean,
    onClick: () -> Unit,
) {
    FlashCard(
        highlighted = active,
        backgroundColor = if (active) accent.copy(if (lightMode) 0.08f else 0.11f) else elevated,
        radius = 14.dp,
        onClick = onClick,
    ) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 13.dp, vertical = 11.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                val pretty = remember(m.id, m.displayName) { m.displayName.ifBlank { prettifyModelId(m.id) } }
                Text(
                    pretty,
                    fontSize = 14.sp,
                    fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium,
                    color = if (active) accent else ink,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                if (!pretty.equals(m.id, ignoreCase = true)) {
                    Text(
                        m.id,
                        fontFamily = FontFamily.Monospace,
                        fontSize = 11.sp,
                        color = muted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                val badges =
                    buildList {
                        if (m.loaded) add("loaded" to mint)
                        if (m.context > 0) {
                            val label =
                                if (m.context >= 1_000_000) "${m.context / 1_000_000}M"
                                else "${m.context / 1000}k"
                            add(label to accent)
                        }
                        if (m.thinking) add("think" to lilac)
                        if (m.tools) add("tools" to mint)
                        if (m.vision) add("vision" to accent)
                        if (m.efforts.isNotEmpty()) add(m.efforts.joinToString("/") { formatEffortLabel(it) } to muted)
                    }
                if (badges.isNotEmpty()) {
                    Row(
                        Modifier.horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                    ) {
                        badges.forEach { (text, tint) -> FlashBadge(text, tint) }
                    }
                }
            }
            if (active) {
                Icon(Icons.Rounded.Check, tr(LocalEnglish.current, "Активна", "Active"), Modifier.size(18.dp), accent)
            }
        }
    }
}

@Composable
internal fun ProvidersSheet(vm: Demo, close: () -> Unit) {
    val en = LocalEnglish.current
    val agent = vm.androidAgent
    val scope = rememberCoroutineScope()
    var editing by remember { mutableStateOf<SavedProvider?>(null) }
    var adding by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    if (adding || editing != null) {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            FlashBackHeader(
                title = if (editing != null) editing!!.name else tr(en, "Новый провайдер", "New provider"),
                subtitle = if (editing != null) tr(en, "Редактирование профиля", "Edit profile") else tr(en, "Выбери пресет или введи URL", "Pick a preset or enter a URL"),
                onBack = {
                    adding = false
                    editing = null
                },
            )
            ProviderEditor(
                vm = vm,
                initial = editing,
                showPresetPicker = editing == null,
                submitLabel = tr(en, "Сохранить и выбрать", "Save & select"),
                onSaved = {
                    adding = false
                    editing = null
                    close()
                },
            )
        }
        return
    }

    val saved = vm.config?.providers.orEmpty()
    Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
        if (saved.isEmpty()) {
            Text(tr(en, "Провайдеры ещё не настроены.", "No providers configured yet."), color = muted, fontSize = 14.sp)
        } else {
            saved.forEach { p ->
                FlashCard(
                    highlighted = p.active,
                    backgroundColor = if (p.active) accent.copy(if (lightMode) 0.08f else 0.11f) else elevated,
                    radius = 14.dp,
                    onClick = {
                        if (busy || agent == null) return@FlashCard
                        busy = true
                        error = null
                        scope.launch {
                            try {
                                vm.applyConfig(
                                    agent.configSetActive(
                                        provider = p.name,
                                        model = p.model,
                                        safeMode = vm.safeMode,
                                    )
                                )
                                close()
                            } catch (e: Exception) {
                                error = e.message ?: tr(en, "Не удалось переключить провайдера.", "Failed to switch provider.")
                            } finally {
                                busy = false
                            }
                        }
                    },
                ) {
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 13.dp, vertical = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Box(
                            Modifier.size(34.dp)
                                .clip(RoundedCornerShape(10.dp))
                                .background(if (p.active) accent.copy(0.14f) else panel)
                                .border(1.dp, if (p.active) accent.copy(0.32f) else edge, RoundedCornerShape(10.dp)),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                if (p.active) Icons.Rounded.Check else Icons.Rounded.Cloud,
                                null,
                                Modifier.size(17.dp),
                                tint = if (p.active) accent else muted,
                            )
                        }
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(
                                p.name,
                                fontWeight = FontWeight.Medium,
                                fontSize = 14.5.sp,
                                color = ink,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                "${p.model.takeIf { it.isNotBlank() }?.let { vm.displayModelName(it) } ?: tr(en, "без модели", "no model")} · ${p.protocol}",
                                fontSize = 12.sp,
                                color = muted,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        Box(
                            Modifier.size(32.dp)
                                .clip(CircleShape)
                                .clickable { editing = p },
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(Icons.Rounded.Edit, tr(en, "Изменить", "Edit"), Modifier.size(16.dp), muted)
                        }
                        if (saved.size > 1) {
                            Box(
                                Modifier.size(32.dp)
                                    .clip(CircleShape)
                                    .clickable {
                                        if (busy || agent == null) return@clickable
                                        busy = true
                                        scope.launch {
                                            try {
                                                vm.applyConfig(agent.configDeleteProvider(p.name))
                                            } catch (e: Exception) {
                                                error = e.message
                                            } finally {
                                                busy = false
                                            }
                                        }
                                    },
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(Icons.Rounded.DeleteOutline, tr(en, "Удалить", "Delete"), Modifier.size(16.dp), muted)
                            }
                        }
                    }
                }
            }
        }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error, fontSize = 13.sp) }
        Spacer(Modifier.height(4.dp))
        FlashButton(
            text = tr(en, "Добавить провайдера (21 пресет)", "Add provider (21 presets)"),
            icon = Icons.Rounded.Add,
            modifier = Modifier.fillMaxWidth(),
            onClick = { adding = true },
        )
    }
}

@Composable
internal fun ProviderEditor(
    vm: Demo,
    initial: SavedProvider?,
    showPresetPicker: Boolean = true,
    submitLabel: String,
    onSaved: () -> Unit,
) {
    val en = LocalEnglish.current
    val agent = vm.androidAgent
    val scope = rememberCoroutineScope()
    val presets = vm.presets
    var showLocal by remember(initial) { mutableStateOf(initial?.url?.startsWith("http://") == true) }
    var name by remember(initial) { mutableStateOf(initial?.name ?: "OpenCode Go") }
    var protocol by remember(initial) { mutableStateOf(initial?.protocol ?: "openai") }
    var url by remember(initial) { mutableStateOf(initial?.url ?: "https://opencode.ai/inference/go/v1") }
    var model by remember(initial) { mutableStateOf(initial?.model ?: "") }
    var key by remember(initial) { mutableStateOf("") }
    var userAgent by remember(initial) { mutableStateOf(initial?.userAgent ?: "") }
    var discovered by remember(initial) { mutableStateOf<List<DiscoveredModelInfo>>(emptyList()) }
    var modelSearch by remember(initial) { mutableStateOf("") }
    var probing by remember(initial) { mutableStateOf(false) }
    var saving by remember(initial) { mutableStateOf(false) }
    var status by remember(initial) { mutableStateOf<String?>(null) }
    var issue by remember(initial) { mutableStateOf<String?>(null) }

    val filteredPresets = remember(presets, showLocal) { presets.filter { it.local == showLocal } }

    Column(verticalArrangement = Arrangement.spacedBy(11.dp)) {
        if (showPresetPicker && presets.isNotEmpty()) {
            FlashSegment(
                options =
                    listOf(
                        false to tr(en, "Облачные API", "Cloud APIs"),
                        true to tr(en, "Локальные серверы", "Local servers"),
                    ),
                selected = showLocal,
                onSelect = { showLocal = it },
            )

            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                filteredPresets.forEach { preset ->
                    FlashPill(
                        label = preset.name,
                        selected = name == preset.name,
                        onClick = {
                            name = preset.name
                            protocol = preset.protocol
                            url = preset.url
                            userAgent = preset.userAgent
                            discovered = emptyList()
                            status = preset.description
                            issue = null
                        },
                    )
                }
            }
        }

        FlashField(
            value = name,
            onValueChange = { name = it },
            label = tr(en, "Название профиля", "Profile name"),
            placeholder = "OpenCode Go",
        )

        FlashField(
            value = url,
            onValueChange = {
                url = it
                issue = null
            },
            label = tr(en, "Адрес API (URL)", "API URL"),
            placeholder = tr(en, "https://... или http://192.168.x.x:1234/v1", "https://... or http://192.168.x.x:1234/v1"),
            mono = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
        )

        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            FlashSectionLabel(tr(en, "Протокол", "Protocol"))
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                listOf("openai" to "OpenAI", "anthropic" to "Anthropic", "gemini" to "Gemini", "ollama" to "Ollama")
                    .forEach { (id, label) ->
                        FlashPill(
                            label = label,
                            selected = protocol == id,
                            onClick = { protocol = id },
                        )
                    }
            }
        }

        FlashField(
            value = key,
            onValueChange = { key = it },
            label =
                if (initial?.hasKey == true) tr(en, "Ключ API (пусто = оставить текущий)", "API key (empty = keep current)")
                else tr(en, "Ключ API (для локальных не нужен)", "API key (optional for local servers)"),
            placeholder = if (initial?.hasKey == true) "••••••••" else "sk-…",
            mono = true,
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
        )

        val trimmedUrl = url.trim()
        val urlHostValid =
            (trimmedUrl.startsWith("https://", ignoreCase = true) ||
                trimmedUrl.startsWith("http://", ignoreCase = true)) &&
                trimmedUrl.substringAfter("://").substringBefore('/').substringBefore('?').substringBefore('#').isNotBlank()

        FlashButton(
            text = if (probing) tr(en, "Подключаюсь…", "Connecting…") else tr(en, "Проверить и найти модели", "Test & discover models"),
            primary = false,
            loading = probing,
            enabled = !probing && urlHostValid,
            icon = Icons.Rounded.Search,
            modifier = Modifier.fillMaxWidth(),
            onClick = {
                if (agent == null || probing || !urlHostValid) return@FlashButton
                probing = true
                issue = null
                status = tr(en, "Проверяю сервер и ищу модели…", "Checking server and fetching models…")
                scope.launch {
                    try {
                        val trimmedName = (initial?.name ?: name).trim()
                        val res = agent.discover(protocol, trimmedUrl, key.trim(), userAgent.trim(), trimmedName)
                        discovered = res.models
                        vm.discoveredModels[trimmedName] = res.models
                        res.models.forEach { vm.registerModelDisplayName(it.id, it.displayName) }
                        if (model.isBlank()) {
                            model = res.active.ifBlank { res.models.firstOrNull()?.id.orEmpty() }
                        }
                        status =
                            when {
                                res.models.isNotEmpty() ->
                                    tr(en, "Подключено · найдено моделей: ${res.models.size}", "Connected · models found: ${res.models.size}")
                                res.reachableWithoutListing ->
                                    tr(
                                        en,
                                        "Сервер отвечает, но список моделей скрыт — введи имя модели ниже.",
                                        "Server responded, but model listing is hidden — enter a model ID below.",
                                    )
                                else -> tr(en, "Сервер отвечает, моделей не найдено.", "Server responded, no models found.")
                            }
                    } catch (e: Exception) {
                        issue = e.message ?: tr(en, "Не удалось подключиться к серверу.", "Failed to connect to server.")
                        status = null
                    } finally {
                        probing = false
                    }
                }
            },
        )

        AnimatedVisibility(discovered.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(7.dp)) {
                if (discovered.size > 6) {
                    FlashField(
                        value = modelSearch,
                        onValueChange = { modelSearch = it },
                        placeholder = tr(en, "Фильтр моделей…", "Filter models…"),
                        leadingIcon = Icons.Rounded.Search,
                        mono = true,
                    )
                }
                val shown =
                    remember(discovered, modelSearch) {
                        if (modelSearch.isBlank()) discovered
                        else {
                            val q = modelSearch.trim()
                            discovered.filter {
                                it.id.contains(q, ignoreCase = true) ||
                                    it.displayName.contains(q, ignoreCase = true)
                            }
                        }
                    }
                shown.take(12).forEach { m ->
                    ModelRowCard(m, model == m.id) { model = m.id }
                }
            }
        }

        FlashField(
            value = model,
            onValueChange = {
                model = it
                issue = null
            },
            label = tr(en, "Модель", "Model"),
            placeholder = "deepseek-v4.1-flash, qwen3.6…",
            mono = true,
        )

        status?.let {
            Text(it, fontSize = 12.sp, color = muted, lineHeight = 17.sp)
        }
        issue?.let {
            Text(it, fontSize = 12.5.sp, color = MaterialTheme.colorScheme.error, lineHeight = 17.sp)
        }

        val valid = urlHostValid && model.isNotBlank()
        FlashButton(
            text = submitLabel,
            primary = true,
            loading = saving,
            enabled = valid && !saving,
            modifier = Modifier.fillMaxWidth(),
            onClick = {
                if (agent == null || saving || !valid) return@FlashButton
                saving = true
                issue = null
                scope.launch {
                    try {
                        val cfg =
                            agent.configSaveProvider(
                                name = name.trim().ifBlank { "Custom" },
                                protocol = protocol,
                                url = trimmedUrl,
                                model = model.trim(),
                                key = key.trim(),
                                userAgent = userAgent.trim(),
                            )
                        vm.applyConfig(cfg)
                        onSaved()
                    } catch (e: Exception) {
                        issue = e.message ?: tr(en, "Не удалось сохранить провайдера.", "Failed to save provider.")
                    } finally {
                        saving = false
                    }
                }
            },
        )
    }
}
