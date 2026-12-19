package dev.flashagent.mobile

import android.content.ContentResolver
import android.graphics.ImageDecoder
import android.net.Uri
import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.*
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Dialog
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@Composable
fun ThreadHeader(vm: Demo, show: (Panel) -> Unit, tap: () -> Unit, drawer: () -> Unit) {
    val first = vm.chat.turns.firstOrNull()
    val en = LocalEnglish.current
    Row(
        Modifier.fillMaxWidth().height(52.dp).padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        IconButton(
            {
                tap()
                drawer()
            },
            Modifier.size(40.dp),
        ) {
            Icon(Icons.Rounded.Menu, tr(en, "Чаты", "Chats"), Modifier.size(21.dp), muted)
        }
        Row(
            Modifier.weight(1f)
                .clip(RoundedCornerShape(10.dp))
                .clickable { show(if (first == null) Panel.Projects else Panel.Context) }
                .padding(horizontal = 8.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.Center,
        ) {
            Box(Modifier.weight(1f, false)) {
                Swap(if (first == null) vm.chat.project.displayName else vm.chat.displayTitle) { title ->
                    Text(
                        title,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                        color = ink,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            Spacer(Modifier.width(3.dp))
            Icon(
                Icons.Rounded.ExpandMore,
                if (first == null) tr(en, "Папка проекта", "Project folder") else tr(en, "Контекст", "Context"),
                Modifier.size(16.dp),
                muted.copy(alpha = 0.78f),
            )
        }
        if (first != null) {
            IconButton(
                {
                    tap()
                    vm.searchOpen = !vm.searchOpen
                    if (!vm.searchOpen) vm.searchQuery = ""
                },
                Modifier.size(38.dp),
            ) {
                Icon(
                    Icons.Rounded.Search,
                    tr(en, "Поиск по чату", "Search chat"),
                    Modifier.size(19.dp),
                    if (vm.searchOpen) accent else muted,
                )
            }
        }
        IconButton(
            {
                if (first == null) show(Panel.Settings)
                else {
                    tap()
                    vm.open()
                }
            },
            Modifier.size(40.dp),
        ) {
            AnimatedContent(first == null, label = "Thread action") { home ->
                Icon(
                    if (home) Icons.Rounded.Tune else Icons.Rounded.EditNote,
                    if (home) tr(en, "Настройки", "Settings") else tr(en, "Новый чат", "New chat"),
                    Modifier.size(20.dp),
                    muted,
                )
            }
        }
    }
}

private fun welcomePhrases(project: String, en: Boolean): List<String> =
    if (en) {
        listOf(
            "What shall we build in $project?",
            "Ready to work in $project",
            "What's on the list today?",
            "Let's dive into $project",
            "What should we ship or fix?",
            "Where do we start today?",
            "Describe a task — let's go",
            "What needs attention in $project?",
        )
    } else {
        listOf(
            "Чем займёмся в $project?",
            "Что соберём сегодня?",
            "С чего начнём в $project?",
            "Какая задача на очереди?",
            "Готов к работе в $project",
            "Что проверим или починим?",
            "Опиши задачу — разберёмся",
            "Куда двигаем $project?",
        )
    }

@Composable
fun Welcome(vm: Demo, tap: () -> Unit, show: (Panel) -> Unit) {
    val en = LocalEnglish.current
    val project = vm.chat.project.displayName
    val phrases = remember(project, en) { welcomePhrases(project, en) }
    var phraseIdx by remember(vm.chat.session) { mutableIntStateOf(phrases.indices.random()) }
    BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        val height = maxHeight
        if (height > 100.dp) {
            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(14.dp),
                modifier = Modifier.padding(horizontal = 32.dp),
            ) {
                if (vm.showMascot) {
                    Mascot(
                        vm = vm,
                        onTap = {
                            tap()
                            phraseIdx = (phraseIdx + 1) % phrases.size
                        },
                    )
                }
                if (height > 165.dp) {
                    Swap(phrases[phraseIdx % phrases.size]) { headline ->
                        Text(
                            text = headline,
                            fontSize = 21.sp,
                            letterSpacing = (-0.45).sp,
                            fontWeight = FontWeight.Medium,
                            color = ink.copy(alpha = 0.92f),
                            textAlign = TextAlign.Center,
                            lineHeight = 27.sp,
                        )
                    }
                }
                Spacer(Modifier.height((height * .06f).coerceAtMost(48.dp)))
            }
        }
    }
}

private suspend fun decodePreview(
    resolver: ContentResolver,
    uri: String,
    limit: Int,
): ImageBitmap? =
    withContext(Dispatchers.IO) {
        try {
            val source = ImageDecoder.createSource(resolver, Uri.parse(uri))
            ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                    decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                    val size = info.size
                    val ratio = maxOf(size.width, size.height) / limit.toFloat()
                    if (ratio > 1f)
                        decoder.setTargetSize(
                            (size.width / ratio).toInt().coerceAtLeast(1),
                            (size.height / ratio).toInt().coerceAtLeast(1),
                        )
                }
                .asImageBitmap()
        } catch (_: java.io.IOException) {
            null
        } catch (_: SecurityException) {
            null
        } catch (_: IllegalArgumentException) {
            null
        }
    }

@Composable
fun Thumbnail(uri: String, modifier: Modifier = Modifier, remove: (() -> Unit)? = null) {
    val en = LocalEnglish.current
    val resolver = LocalContext.current.contentResolver
    var zoom by remember(uri) { mutableStateOf(false) }
    val draft = remove != null
    val side = if (draft) 72.dp else 114.dp
    val limit =
        with(LocalDensity.current) {
            (side * 2.5f).roundToPx().coerceIn(320, 1280)
        }
    val bmp by
        key(uri) {
            produceState<ImageBitmap?>(null, limit) { value = decodePreview(resolver, uri, limit) }
        }
    val shape = RoundedCornerShape(if (draft) 10.dp else 16.dp)
    Box(modifier.size(side)) {
        Box(
            Modifier.fillMaxSize()
                .clip(shape)
                .background(elevated)
                .clickable { zoom = true },
            contentAlignment = Alignment.Center,
        ) {
            bmp?.let {
                Image(
                    it,
                    tr(en, "Открыть изображение", "Open image"),
                    Modifier.fillMaxSize(),
                    contentScale = ContentScale.Crop,
                    filterQuality = FilterQuality.Medium,
                )
            }
                ?: Icon(
                    Icons.Rounded.Image,
                    tr(en, "Изображение", "Image"),
                    Modifier.size(56.dp).padding(16.dp),
                    tint = muted,
                )
        }
        if (remove != null)
            IconButton(
                remove,
                Modifier.align(Alignment.TopEnd)
                    .offset(x = 10.dp, y = (-10).dp)
                    .size(32.dp),
            ) {
                Icon(
                    Icons.Rounded.Close,
                    tr(en, "Убрать изображение", "Remove image"),
                    Modifier.background(Color.Black.copy(.78f), CircleShape)
                        .padding(4.dp)
                        .size(14.dp),
                    Color.White,
                )
            }
    }
    if (zoom)
        Dialog({ zoom = false }) {
            val full by produceState(bmp, uri) { value = decodePreview(resolver, uri, 1800) }
            Box(
                Modifier.fillMaxWidth().clickable { zoom = false },
                contentAlignment = Alignment.Center,
            ) {
                full?.let {
                    Image(
                        it,
                        tr(en, "Закрыть изображение", "Close image"),
                        Modifier.fillMaxWidth(),
                        contentScale = ContentScale.Fit,
                    )
                } ?: Text(tr(en, "Изображение недоступно", "Image unavailable"))
            }
        }
}

@Composable
private fun Modifier.composerRim(vm: Demo, focused: Boolean, busy: Boolean, corner: Dp): Modifier {
    val waiting = vm.active?.stage == Stage.Approval
    val idleRim = if (lightMode) Color(0xffdedee6) else Color(0xff25252b)
    val focusRim = if (lightMode) Color(0xffbebec9) else Color(0xff3c3c46)
    val target =
        when {
            waiting -> warn.copy(alpha = 0.65f)
            busy -> strongEdge
            focused -> focusRim
            else -> idleRim
        }
    val borderColor by animateColorAsState(target, tween(160), label = "ComposerRim")
    val pulseAlpha =
        if (vm.motion && busy && !waiting)
            rememberInfiniteTransition(label = "RimBreath")
                .animateFloat(
                    0.5f,
                    1f,
                    infiniteRepeatable(tween(1500, easing = FastOutSlowInEasing), RepeatMode.Reverse),
                    label = "Breath",
                )
        else remember { mutableFloatStateOf(1f) }
    return drawWithCache {
        val stroke = Stroke(width = 0.8.dp.toPx())
        val path =
            Path().apply {
                addRoundRect(
                    RoundRect(
                        Rect(Offset.Zero, size).deflate(stroke.width / 2),
                        CornerRadius(corner.toPx() - stroke.width / 2),
                    )
                )
            }
        onDrawWithContent {
            drawContent()
            drawPath(path, borderColor, style = stroke, alpha = pulseAlpha.value)
        }
    }
}

@Composable
private fun liveComposerPhrases(vm: Demo, en: Boolean): List<String> {
    if (vm.compacting) {
        return if (en) listOf("Compacting context…", "Summarizing history…", "Freeing token budget…")
        else listOf("Сжимаю контекст…", "Составляю сводку…", "Освобождаю токены…")
    }
    val active = vm.active ?: return emptyList()
    if (active.stage == Stage.Approval) {
        return if (en) listOf("Waiting for approval…", "Review the action above…")
        else listOf("Жду подтверждения…", "Проверь действие выше…")
    }
    val lastTool = active.actions.lastOrNull()?.takeIf { it.output == null && !it.declined }?.tool
    return when (lastTool) {
        "delegate_execution" ->
            if (en) listOf("Executor working…", "Running delegated task…")
            else listOf("Экзекьютор работает…", "Выполняю делегированную задачу…")
        "run_shell" ->
            if (en) listOf("Running command…", "Executing in ${vm.activeDistroName}…", "Waiting for output…")
            else listOf("Выполняю команду…", "Работаю в ${vm.activeDistroName}…", "Жду вывод…")
        "android_sh" ->
            if (en) listOf("Running android sh…", "Querying Android host…")
            else listOf("Выполняю android sh…", "Обращаюсь к Android…")
        "read", "read_file" ->
            if (en) listOf("Reading file…", "Inspecting code…")
            else listOf("Читаю файл…", "Изучаю код…")
        "search", "grep", "find", "list", "list_dir" ->
            if (en) listOf("Searching project…", "Scanning files…")
            else listOf("Ищу по проекту…", "Просматриваю файлы…")
        "edit", "write" ->
            if (en) listOf("Applying edits…", "Updating file…")
            else listOf("Готовлю правку…", "Обновляю файл…")
        "spawn_agent" ->
            if (en) listOf("Running subagent…", "Waiting for helper…")
            else listOf("Работает субагент…", "Жду результат…")
        "web_fetch", "web_search" ->
            if (en) listOf("Searching the web…", "Fetching page…")
            else listOf("Ищу в сети…", "Загружаю страницу…")
        else ->
            when {
                active.stage == Stage.Stream ->
                    if (en) listOf("Writing answer…", "Type to steer…")
                    else listOf("Пишу ответ…", "Напиши, чтобы уточнить…")
                active.activeRole.equals("executor", ignoreCase = true) ->
                    if (en) listOf("Executor working…", "Implementing changes…")
                    else listOf("Экзекьютор работает…", "Реализую шаги…")
                else ->
                    if (en) listOf("Thinking…", "Analyzing context…", "Planning next step…")
                    else listOf("Думаю…", "Анализирую контекст…", "Планирую шаг…")
            }
    }
}

@Composable
fun ComposeBar(vm: Demo, show: (Panel) -> Unit, send: (String) -> Unit, tap: () -> Unit) {
    val en = LocalEnglish.current
    val chat = vm.chat
    val busy = vm.active != null || vm.compacting
    val ready = vm.canSend()
    var focused by remember { mutableStateOf(false) }
    val geometry = composerGeometry()
    val context = LocalContext.current
    val focusRequester = remember { FocusRequester() }
    val shape = RoundedCornerShape(geometry.radius)
    val voiceScope = rememberCoroutineScope()
    val voice = remember(context) {
        InlineVoiceController(
            context = context,
            scope = voiceScope,
            onResult = { merged -> vm.chat.draft = merged },
            onError = { msg ->
                android.widget.Toast.makeText(context, msg, android.widget.Toast.LENGTH_SHORT).show()
            },
        )
    }
    DisposableEffect(voice) { onDispose { voice.release() } }
    val micPermission =
        androidx.activity.compose.rememberLauncherForActivityResult(
            androidx.activity.result.contract.ActivityResultContracts.RequestPermission()
        ) { granted ->
            if (granted) voice.start(vm)
            else {
                android.widget.Toast.makeText(
                    context,
                    tr(en, "Нужен доступ к микрофону для голосового ввода", "Microphone permission required for voice input"),
                    android.widget.Toast.LENGTH_SHORT,
                ).show()
            }
        }
    val phrases = liveComposerPhrases(vm, en)
    var phraseIdx by remember(phrases) { mutableIntStateOf(0) }
    LaunchedEffect(busy, phrases) {
        if (!busy || phrases.size <= 1) return@LaunchedEffect
        while (true) {
            kotlinx.coroutines.delay(2400L)
            phraseIdx = (phraseIdx + 1) % phrases.size
        }
    }
    val warnPct = (vm.config?.contextWarnThreshold ?: 80).let { if (it in 50..95) it else 0 }
    val showWarn =
        !busy &&
            chat.turns.isNotEmpty() &&
            vm.contextWindow > 0 &&
            warnPct > 0 &&
            vm.contextFill >= warnPct / 100f

    // Approval bar anchored right above the composer so thumb-zone buttons never scroll away.
    val activeTurn = vm.active
    val pendingApproval =
        activeTurn?.actions?.lastOrNull { it.token != null && !it.declined && it.output == null }

    Column(
        Modifier.fillMaxWidth()
            .padding(start = geometry.side, end = geometry.side, bottom = geometry.bottom),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        AnimatedVisibility(
            visible = activeTurn != null && pendingApproval != null,
            enter = FlashMotion.BlockEnter,
            exit = FlashMotion.BlockExit,
        ) {
            if (activeTurn != null && pendingApproval != null) {
                val act = pendingApproval
                Row(
                    Modifier.fillMaxWidth()
                        .clip(RoundedCornerShape(14.dp))
                        .background(panel)
                        .border(0.8.dp, warn.copy(alpha = 0.45f), RoundedCornerShape(14.dp))
                        .padding(horizontal = 12.dp, vertical = 9.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Icon(Icons.Rounded.Shield, null, Modifier.size(16.dp), tint = warn)
                    Text(
                        act.caption.ifBlank { act.details }.ifBlank { act.tool },
                        Modifier.weight(1f),
                        fontSize = 12.5.sp,
                        color = ink,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        tr(en, "Отклонить", "Deny"),
                        Modifier.clip(CircleShape)
                            .background(elevated)
                            .clickable {
                                tap()
                                vm.answer(activeTurn, act, false)
                            }
                            .padding(horizontal = 11.dp, vertical = 6.dp),
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                        color = muted,
                    )
                    Text(
                        tr(en, "Разрешить", "Allow"),
                        Modifier.clip(CircleShape)
                            .background(accent)
                            .clickable {
                                tap()
                                vm.answer(activeTurn, act, true)
                            }
                            .padding(horizontal = 12.dp, vertical = 6.dp),
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = MaterialTheme.colorScheme.onPrimary,
                    )
                }
            }
        }
        AnimatedVisibility(showWarn) {
            Row(
                Modifier.fillMaxWidth()
                    .clip(RoundedCornerShape(14.dp))
                    .background(panel)
                    .padding(start = 12.dp, end = 7.dp, top = 6.dp, bottom = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Icon(Icons.Rounded.WarningAmber, null, Modifier.size(15.dp), tint = warn)
                Text(
                    tr(
                        en,
                        "Контекст ${(vm.contextFill * 100).toInt()}% · /compact освободит место",
                        "Context ${(vm.contextFill * 100).toInt()}% · /compact frees space",
                    ),
                    Modifier.weight(1f),
                    fontSize = 12.sp,
                    color = ink.copy(0.88f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                FlashPill(label = tr(en, "Сжать", "Compact"), icon = Icons.Rounded.Compress) {
                    tap()
                    vm.compactContext()
                }
            }
        }
        AnimatedVisibility(chat.goal.isNotBlank()) {
            Row(
                Modifier.fillMaxWidth()
                    .clip(RoundedCornerShape(14.dp))
                    .background(panel)
                    .clickable { show(Panel.Goal) }
                    .padding(start = 12.dp, end = 6.dp, top = 6.dp, bottom = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp),
            ) {
                Icon(Icons.Rounded.Flag, null, Modifier.size(14.dp), tint = accent)
                Text(
                    chat.goal.replace('\n', ' ').trim(),
                    Modifier.weight(1f),
                    fontSize = 12.sp,
                    color = ink.copy(0.88f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Box(
                    Modifier.size(24.dp)
                        .clip(CircleShape)
                        .clickable {
                            tap()
                            chat.goal = ""
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Icons.Rounded.Close, tr(en, "Сбросить цель", "Clear goal"), Modifier.size(14.dp), tint = muted)
                }
            }
        }

        // Fixed compact 2-row composer card (Claude/Codex style): lifted with soft shadow, zero button teleporting.
        Column(
            Modifier.fillMaxWidth()
                .shadow(
                    elevation = if (lightMode) 8.dp else 14.dp,
                    shape = shape,
                    ambientColor = Color.Black.copy(alpha = if (lightMode) 0.14f else 0.55f),
                    spotColor = Color.Black.copy(alpha = if (lightMode) 0.18f else 0.65f),
                )
                .clip(shape)
                .background(panel)
                .composerRim(vm, focused, busy || voice.state == VoiceState.Listening, geometry.radius)
                .padding(horizontal = 10.dp, vertical = 6.dp)
        ) {
            AnimatedVisibility(chat.image != null || chat.attachment != null) {
                Row(
                    Modifier.padding(start = 4.dp, end = 4.dp, top = 4.dp, bottom = 6.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    chat.image?.let { Thumbnail(it) { chat.image = null } }
                    chat.attachment?.let { name ->
                        FlashPill(
                            label = name,
                            icon = Icons.Rounded.Close,
                            mono = true,
                        ) {
                            chat.attachment = null
                            chat.document = null
                        }
                    }
                }
            }

            if (voice.state != VoiceState.Idle) {
                Box(
                    Modifier.fillMaxWidth().heightIn(min = 78.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    VoiceRecorderBar(controller = voice, vm = vm, en = en)
                }
            } else {
                val attachAngle by
                    animateFloatAsState(
                        if (vm.panel == Panel.Files) 135f else 0f,
                        tween(160),
                        label = "Attach",
                    )
                val canSteer =
                    busy &&
                        vm.connection != null &&
                        chat.draft.isNotBlank() &&
                        chat.draft.length <= 8000 &&
                        vm.active?.stage != Stage.Approval &&
                        vm.active?.queued == null &&
                        chat.image == null &&
                        chat.attachment == null
                val btnBg by
                    animateColorAsState(
                        when {
                            canSteer -> accent
                            busy -> ink
                            ready -> accent
                            else -> elevated
                        },
                        tween(140),
                        label = "SendBg",
                    )

                // Row 1: Text input (grows cleanly up to 5 lines)
                Box(
                    Modifier.fillMaxWidth()
                        .defaultMinSize(minHeight = 36.dp)
                        .clickable(interactionSource = null, indication = null) {
                            runCatching { focusRequester.requestFocus() }
                        },
                    contentAlignment = Alignment.CenterStart,
                ) {
                    val showExpand = chat.draft.length > 90 || chat.draft.count { it == '\n' } >= 2
                    BasicTextField(
                        chat.draft,
                        { chat.draft = it },
                        Modifier.fillMaxWidth()
                            .focusRequester(focusRequester)
                            .onFocusChanged { focused = it.isFocused }
                            .padding(
                                start = 6.dp,
                                end = if (showExpand) 34.dp else 6.dp,
                                top = 5.dp,
                                bottom = 5.dp,
                            ),
                        textStyle = TextStyle(color = ink, fontSize = 15.5.sp, lineHeight = 22.sp),
                        keyboardOptions =
                            KeyboardOptions(
                                capitalization = KeyboardCapitalization.Sentences,
                                autoCorrectEnabled = true,
                                keyboardType = KeyboardType.Text,
                            ),
                        maxLines = 5,
                        cursorBrush = SolidColor(accent),
                        decorationBox = { field ->
                            Box(
                                Modifier.fillMaxWidth(),
                                contentAlignment = Alignment.CenterStart,
                            ) {
                                if (chat.draft.isEmpty()) {
                                    if (busy && phrases.isNotEmpty()) {
                                        val label = phrases[phraseIdx % phrases.size]
                                        AnimatedContent(
                                            targetState = label,
                                            transitionSpec = {
                                                (fadeIn(tween(200)) + slideInVertically { it / 4 }) togetherWith
                                                    (fadeOut(tween(140)) + slideOutVertically { -it / 4 })
                                            },
                                            label = "ComposerHint",
                                        ) { text ->
                                            Text(
                                                text,
                                                color = ink.copy(alpha = 0.72f),
                                                fontSize = 14.5.sp,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                            )
                                        }
                                    } else {
                                        Text(
                                            tr(en, "Напиши задачу или /", "Message FlashAgent or /"),
                                            color = muted.copy(0.72f),
                                            fontSize = 15.sp,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                }
                                field()
                            }
                        },
                    )
                    if (showExpand) {
                        IconButton(
                            { show(Panel.Editor) },
                            Modifier.align(Alignment.TopEnd).size(30.dp),
                        ) {
                            Icon(
                                Icons.Rounded.OpenInFull,
                                tr(en, "Полный редактор", "Full editor"),
                                Modifier.size(15.dp),
                                tint = muted,
                            )
                        }
                    }
                }

                // Row 2: Fixed compact action bar (never jumps/teleports)
                Row(
                    Modifier.fillMaxWidth().height(36.dp).padding(top = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Box(
                        Modifier.size(32.dp)
                            .clip(CircleShape)
                            .clickable(onClickLabel = tr(en, "Вложения", "Attachments")) {
                                show(Panel.Files)
                            },
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            Icons.Rounded.Add,
                            tr(en, "Вложения", "Attachments"),
                            Modifier.size(20.dp).graphicsLayer { rotationZ = attachAngle },
                            tint = muted,
                        )
                    }
                    Row(
                        Modifier.weight(1f)
                            .height(32.dp)
                            .clip(RoundedCornerShape(10.dp))
                            .clickable { show(Panel.Models) }
                            .padding(horizontal = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(3.dp),
                    ) {
                        Box(Modifier.weight(1f, false)) {
                            Swap(vm.modelLabel) {
                                Text(
                                    it,
                                    fontSize = 13.sp,
                                    fontWeight = FontWeight.Medium,
                                    color = ink.copy(0.84f),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                        Icon(
                            Icons.Rounded.KeyboardArrowDown,
                            null,
                            Modifier.size(15.dp),
                            tint = muted.copy(0.7f),
                        )
                    }
                    Box(
                        Modifier.height(26.dp)
                            .clip(CircleShape)
                            .background(elevated)
                            .clickable { show(Panel.Effort) }
                            .padding(horizontal = 9.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            formatEffortLabel(chat.effort),
                            fontSize = 11.sp,
                            fontFamily = FontFamily.Monospace,
                            color = muted,
                        )
                    }
                    ContextRing(
                        vm = vm,
                        onClick = { show(Panel.Context) },
                        onLongClick = { show(Panel.Doctor) },
                    )
                    if (!vm.sandboxInstalled) {
                        IconButton({ show(Panel.Mode) }, Modifier.size(30.dp)) {
                            AnimatedContent(vm.mode, label = "Permission") { mode ->
                                if (mode == Mode.Yolo) {
                                    Text(
                                        "YOLO",
                                        fontSize = 10.sp,
                                        fontWeight = FontWeight.Bold,
                                        color = MaterialTheme.colorScheme.error,
                                    )
                                } else {
                                    Icon(
                                        mode.icon,
                                        mode.localizedTitle(en),
                                        Modifier.size(17.dp),
                                        when (mode) {
                                            Mode.Yolo -> MaterialTheme.colorScheme.error
                                            Mode.AcceptAll -> warn
                                            else -> muted
                                        },
                                    )
                                }
                            }
                        }
                    }
                    Box(
                        Modifier.size(32.dp)
                            .clip(CircleShape)
                            .background(btnBg)
                            .clickable {
                                when {
                                    canSteer -> {
                                        tap()
                                        vm.steer()
                                    }
                                    busy -> {
                                        tap()
                                        vm.stop()
                                    }
                                    ready -> send(chat.draft)
                                    else -> {
                                        tap()
                                        val granted =
                                            androidx.core.content.ContextCompat.checkSelfPermission(
                                                context,
                                                android.Manifest.permission.RECORD_AUDIO,
                                            ) == android.content.pm.PackageManager.PERMISSION_GRANTED
                                        if (granted) voice.start(vm)
                                        else micPermission.launch(android.Manifest.permission.RECORD_AUDIO)
                                    }
                                }
                            },
                        contentAlignment = Alignment.Center,
                    ) {
                        AnimatedContent(
                            when {
                                canSteer -> 3
                                busy -> 2
                                ready -> 1
                                else -> 0
                            },
                            transitionSpec = {
                                (fadeIn(tween(120)) + scaleIn(initialScale = 0.85f, animationSpec = tween(120))) togetherWith
                                    (fadeOut(tween(90)) + scaleOut(targetScale = 0.85f, animationSpec = tween(90)))
                            },
                            label = "Send",
                        ) { level ->
                            when (level) {
                                0 ->
                                    Icon(
                                        Icons.Rounded.Mic,
                                        tr(en, "Голосовой ввод", "Voice input"),
                                        Modifier.size(17.dp),
                                        muted,
                                    )
                                1, 3 ->
                                    Icon(
                                        Icons.Rounded.ArrowUpward,
                                        if (level == 3) tr(en, "Передать уточнение", "Send steer")
                                        else tr(en, "Отправить", "Send"),
                                        Modifier.size(17.dp),
                                        MaterialTheme.colorScheme.onPrimary,
                                    )
                                else ->
                                    Icon(
                                        Icons.Rounded.Stop,
                                        tr(en, "Остановить", "Stop"),
                                        Modifier.size(16.dp),
                                        MaterialTheme.colorScheme.background,
                                    )
                            }
                        }
                    }
                }
            }
        }
    }
}

@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
private fun ContextRing(vm: Demo, onClick: () -> Unit, onLongClick: () -> Unit) {
    val en = LocalEnglish.current
    val haptic = LocalHapticFeedback.current
    val showDockedMascot = vm.showMascot && vm.chat.turns.isNotEmpty()
    val mood = if (showDockedMascot) rememberMascotMood(vm) else MascotMood.Idle
    val fill by animateFloatAsState(vm.contextFill, tween(220), label = "ContextFill")
    val warnPct = (vm.config?.contextWarnThreshold ?: 80).let { if (it in 50..95) it else 0 }
    val warnRatio = if (warnPct > 0) warnPct / 100f else Float.POSITIVE_INFINITY
    val arcColor by
        animateColorAsState(
            when {
                mood == MascotMood.Approval -> warn
                mood == MascotMood.Error -> MaterialTheme.colorScheme.error
                fill >= 0.90f -> MaterialTheme.colorScheme.error
                fill >= warnRatio -> warn
                fill > 0f -> accent
                else -> muted
            },
            label = "ContextColor",
        )
    val trackColor = strongEdge.copy(alpha = 0.45f)
    val outerSize by animateDpAsState(if (showDockedMascot) 32.dp else 26.dp, tween(200), label = "DockSize")
    Box(
        Modifier.size(outerSize)
            .clip(CircleShape)
            .background(elevated)
            .combinedClickable(
                onClickLabel = tr(en, "Контекст и статус", "Context & status"),
                onClick = onClick,
                onLongClickLabel = tr(en, "Диагностика", "Diagnostics"),
                onLongClick = {
                    if (vm.haptics) haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                    onLongClick()
                },
            ),
        contentAlignment = Alignment.Center,
    ) {
        val ringDiameter = if (showDockedMascot) 28.dp else 14.dp
        Canvas(Modifier.size(ringDiameter)) {
            val stroke = Stroke(width = (if (showDockedMascot) 1.7.dp else 1.9.dp).toPx(), cap = StrokeCap.Round)
            val pad = stroke.width / 2f
            val arcSize = Size(size.width - stroke.width, size.height - stroke.width)
            drawArc(
                color = trackColor,
                startAngle = 0f,
                sweepAngle = 360f,
                useCenter = false,
                topLeft = Offset(pad, pad),
                size = arcSize,
                style = stroke,
            )
            val sweep = (fill * 360f).coerceAtLeast(if (vm.contextUsedTokens > 0L) 18f else 0f)
            if (sweep > 0f) {
                drawArc(
                    color = arcColor,
                    startAngle = -90f,
                    sweepAngle = sweep,
                    useCenter = false,
                    topLeft = Offset(pad, pad),
                    size = arcSize,
                    style = stroke,
                )
            }
        }
        AnimatedVisibility(
            visible = showDockedMascot,
            enter = fadeIn(tween(220)) + scaleIn(initialScale = 0.55f, animationSpec = tween(220)),
            exit = fadeOut(tween(140)) + scaleOut(targetScale = 0.55f, animationSpec = tween(140)),
        ) {
            MascotMini(vm = vm, mood = mood, width = 16.dp)
        }
    }
}
