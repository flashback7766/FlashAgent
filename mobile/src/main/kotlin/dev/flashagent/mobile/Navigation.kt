package dev.flashagent.mobile

import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.launch

@Composable
fun Brand() {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Image(painterResource(R.drawable.flash), null, Modifier.size(22.dp))
        Text(
            "FlashAgent",
            fontSize = 18.sp,
            letterSpacing = (-.5).sp,
            fontWeight = FontWeight.SemiBold,
            color = ink,
        )
        FlashBadge(
            androidx.compose.ui.res.stringResource(R.string.app_version).substringBefore("-"),
            accent,
        )
    }
}

@Composable
fun Glyph(icon: ImageVector, tint: Color, modifier: Modifier = Modifier) {
    val shape = RoundedCornerShape(10.dp)
    Box(
        modifier
            .size(34.dp)
            .background(elevated, shape)
            .border(1.dp, edge, shape),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, null, Modifier.size(17.dp), tint)
    }
}

@Composable
fun Chats(vm: Demo, state: DrawerState, tap: () -> Unit) {
    val scope = rememberCoroutineScope()
    val context = androidx.compose.ui.platform.LocalContext.current
    val en = LocalEnglish.current
    var query by remember { mutableStateOf("") }
    var confirmDelete by remember { mutableStateOf<Chat?>(null) }
    var renaming by remember { mutableStateOf<Chat?>(null) }
    var renameText by remember { mutableStateOf("") }
    LaunchedEffect(state.isClosed) {
        if (state.isClosed) {
            confirmDelete = null
            renaming = null
        }
    }
    fun choose(action: () -> Unit) {
        tap()
        confirmDelete = null
        renaming = null
        scope.launch {
            state.close()
            query = ""
            action()
        }
    }
    ModalDrawerSheet(
        drawerState = state,
        drawerContainerColor = MaterialTheme.colorScheme.background,
        drawerContentColor = ink,
        drawerShape = RoundedCornerShape(topEnd = 24.dp, bottomEnd = 24.dp),
        modifier = Modifier.fillMaxWidth(.86f),
    ) {
        Column(
            Modifier.fillMaxSize().padding(horizontal = 16.dp, vertical = 10.dp).imePadding(),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(
                Modifier.fillMaxWidth().padding(start = 4.dp, top = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Brand()
                Spacer(Modifier.weight(1f))
                IconButton(
                    onClick = { choose {} },
                    modifier = Modifier.size(34.dp),
                ) {
                    Icon(Icons.Rounded.Close, tr(en, "Закрыть", "Close"), Modifier.size(19.dp), muted)
                }
            }

            FlashField(
                value = query,
                onValueChange = { query = it },
                placeholder = tr(en, "Поиск по чатам…", "Search chats…"),
                leadingIcon = Icons.Rounded.Search,
            )

            FlashButton(
                text = tr(en, "Новый чат", "New chat"),
                primary = false,
                icon = Icons.Rounded.Add,
                modifier = Modifier.fillMaxWidth(),
            ) {
                choose { vm.open() }
            }

            FlashSectionLabel(tr(en, "История", "History"), Modifier.padding(top = 4.dp))

            val historyKey = vm.history.map { Triple(it.session, it.pinned, it.displayTitle) }
            val matches =
                remember(vm.history.toList(), historyKey, query) {
                    vm.history
                        .filter { old ->
                            query.isBlank() ||
                                old.displayTitle.contains(query, true) ||
                                old.project.displayName.contains(query, true) ||
                                old.turns.any {
                                    it.title.contains(query, true) ||
                                        it.prompt.contains(query, true) ||
                                        it.text.contains(query, true)
                                }
                        }
                        .sortedByDescending { it.pinned }
                }
            val historyListState = rememberLazyListState()
            LazyColumn(
                state = historyListState,
                modifier =
                    Modifier.weight(1f)
                        .verticalFadeMask(
                            topFade = 20.dp,
                            bottomFade = 30.dp,
                            showTop = historyListState.canScrollBackward,
                            showBottom = historyListState.canScrollForward,
                        ),
                contentPadding = PaddingValues(top = 4.dp, bottom = 12.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                if (matches.isEmpty())
                    item {
                        Text(
                            if (query.isEmpty()) tr(en, "Пока нет сохранённых чатов", "No saved chats yet")
                            else tr(en, "Ничего не найдено", "Nothing found"),
                            Modifier.padding(horizontal = 6.dp, vertical = 10.dp),
                            color = muted,
                            fontSize = 13.5.sp,
                        )
                    }
                items(matches, key = { it.session }) { old ->
                    val selected = old === vm.chat
                    val armed = confirmDelete === old
                    val isRenaming = renaming === old
                    val rowShape = RoundedCornerShape(12.dp)
                    if (isRenaming) {
                        Row(
                            Modifier.fillMaxWidth().padding(vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            FlashField(
                                value = renameText,
                                onValueChange = { renameText = it },
                                placeholder = tr(en, "Название чата", "Chat title"),
                                modifier = Modifier.weight(1f),
                            )
                            Box(
                                Modifier.size(34.dp)
                                    .clip(CircleShape)
                                    .background(accent)
                                    .clickable {
                                        tap()
                                        old.customTitle = renameText.trim()
                                        renaming = null
                                    },
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(Icons.Rounded.Check, tr(en, "Сохранить", "Save"), Modifier.size(17.dp), MaterialTheme.colorScheme.onPrimary)
                            }
                        }
                    } else {
                        Row(
                            Modifier.fillMaxWidth()
                                .animateItem()
                                .clip(rowShape)
                                .then(if (selected) Modifier.background(elevated) else Modifier)
                                .clickable {
                                    confirmDelete = null
                                    choose { vm.open(old) }
                                }
                                .padding(start = 11.dp, end = 4.dp, top = 10.dp, bottom = 10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(9.dp),
                        ) {
                            Icon(
                                if (old.pinned) Icons.Rounded.PushPin else Icons.Rounded.ChatBubbleOutline,
                                null,
                                Modifier.size(15.dp),
                                if (old.pinned || selected) accent else muted,
                            )
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                Text(
                                    old.displayTitle,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    fontWeight = FontWeight.Medium,
                                    fontSize = 14.sp,
                                    color = ink,
                                )
                                Text(
                                    old.project.displayName +
                                        " · " +
                                        vm.displayModelName(old.project.connection?.model ?: vm.modelName),
                                    color = muted,
                                    fontSize = 11.5.sp,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            Box(
                                Modifier.size(28.dp)
                                    .clip(CircleShape)
                                    .clickable {
                                        tap()
                                        old.pinned = !old.pinned
                                    },
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(
                                    Icons.Rounded.PushPin,
                                    if (old.pinned) tr(en, "Открепить", "Unpin") else tr(en, "Закрепить", "Pin"),
                                    Modifier.size(14.dp),
                                    tint = if (old.pinned) accent else muted.copy(0.45f),
                                )
                            }
                            Box(
                                Modifier.size(28.dp)
                                    .clip(CircleShape)
                                    .clickable {
                                        tap()
                                        renameText = old.displayTitle
                                        renaming = old
                                        confirmDelete = null
                                    },
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(Icons.Rounded.Edit, tr(en, "Переименовать", "Rename"), Modifier.size(14.dp), tint = muted.copy(0.55f))
                            }
                            Box(
                                Modifier.size(28.dp)
                                    .clip(CircleShape)
                                    .then(
                                        if (armed) Modifier.background(MaterialTheme.colorScheme.error.copy(0.14f))
                                        else Modifier
                                    )
                                    .clickable {
                                        tap()
                                        if (armed) {
                                            confirmDelete = null
                                            vm.deleteChat(old)
                                        } else {
                                            confirmDelete = old
                                        }
                                    },
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(
                                    if (armed) Icons.Rounded.DeleteForever else Icons.Rounded.DeleteOutline,
                                    if (armed) tr(en, "Подтвердить удаление", "Confirm delete") else tr(en, "Удалить чат", "Delete chat"),
                                    Modifier.size(15.dp),
                                    tint = if (armed) MaterialTheme.colorScheme.error else muted.copy(0.55f),
                                )
                            }
                        }
                    }
                }
            }

            FlashDivider()
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    FlashPill(
                        label = tr(en, "Терминал", "Terminal"),
                        icon = Icons.Rounded.Terminal,
                        modifier = Modifier.weight(1f),
                    ) {
                        choose {
                            val ws = vm.chat.project.path.ifBlank { vm.workspacePath }
                            TerminalActivity.launch(context, ws, vm.activeDistroId)
                        }
                    }
                    FlashPill(
                        label = if (vm.sandboxInstalled) vm.activeDistroName else "Linux",
                        icon = Icons.Rounded.Dns,
                        modifier = Modifier.weight(1f),
                    ) {
                        choose { vm.panel = Panel.Sandbox }
                    }
                    FlashPill(
                        label = "API",
                        icon = Icons.Rounded.Cloud,
                        modifier = Modifier.weight(1f),
                    ) {
                        choose { vm.panel = Panel.Providers }
                    }
                }
                FlashRow(
                    icon = Icons.Rounded.Settings,
                    title = tr(en, "Настройки", "Settings"),
                    showChevron = true,
                ) {
                    choose { vm.panel = Panel.Settings }
                }
            }
        }
    }
}

// Stagger the first appearance only, never replay on each recomposition.
@Composable
fun Reveal(index: Int, enabled: Boolean, content: @Composable () -> Unit) {
    val progress = remember { Animatable(if (enabled) 0f else 1f) }
    LaunchedEffect(enabled) {
        if (enabled) progress.animateTo(1f, tween(330, index * 54, LinearOutSlowInEasing))
        else progress.snapTo(1f)
    }
    Box(
        Modifier.graphicsLayer {
            alpha = progress.value
            translationY = 14.dp.toPx() * (1f - progress.value)
        }
    ) {
        content()
    }
}
