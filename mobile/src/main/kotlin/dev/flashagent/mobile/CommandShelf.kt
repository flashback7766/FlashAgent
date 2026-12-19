package dev.flashagent.mobile

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.HelpCenter
import androidx.compose.material.icons.rounded.AutoAwesome
import androidx.compose.material.icons.rounded.Bolt
import androidx.compose.material.icons.rounded.Build
import androidx.compose.material.icons.rounded.Cloud
import androidx.compose.material.icons.rounded.DataUsage
import androidx.compose.material.icons.rounded.DeleteSweep
import androidx.compose.material.icons.rounded.Groups
import androidx.compose.material.icons.rounded.History
import androidx.compose.material.icons.rounded.Layers
import androidx.compose.material.icons.rounded.Palette
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
internal fun CommandShelf(query: String, commands: List<String>, select: (String) -> Unit) {
    val isSlashQuery = query.startsWith("/") && query.none(Char::isWhitespace)
    val matches =
        remember(query, commands, isSlashQuery) {
            if (!isSlashQuery) {
                emptyList()
            } else {
                commands
                    .asSequence()
                    .filter { it.startsWith(query, ignoreCase = true) }
                    .distinct()
                    .toList()
            }
        }

    var displayedCommands by remember { mutableStateOf<List<String>>(emptyList()) }
    var activeQuery by remember { mutableStateOf("") }
    LaunchedEffect(matches, query) {
        if (matches.isNotEmpty()) {
            displayedCommands = matches
            activeQuery = query
        }
    }
    val shownCommands = if (matches.isNotEmpty()) matches else displayedCommands
    val shownQuery = if (matches.isNotEmpty()) query else activeQuery

    val visible = isSlashQuery && matches.isNotEmpty()
    val listState = rememberLazyListState()

    LaunchedEffect(query, visible) {
        if (visible && listState.firstVisibleItemIndex > 0) {
            listState.scrollToItem(0)
        }
    }

    val inkColor = ink
    val panelColor = panel
    val mutedColor = muted
    val accentColor = accent
    val edgeColor = edge

    AnimatedVisibility(
        visible = visible,
        enter =
            fadeIn(animationSpec = tween(durationMillis = 140)) +
                expandVertically(
                    animationSpec = tween(durationMillis = 170),
                    expandFrom = Alignment.Bottom,
                ),
        exit =
            fadeOut(animationSpec = tween(durationMillis = 110)) +
                shrinkVertically(
                    animationSpec = tween(durationMillis = 140),
                    shrinkTowards = Alignment.Bottom,
                ),
    ) {
        Surface(
            modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp).heightIn(max = 220.dp),
            shape = RoundedCornerShape(16.dp),
            color = panelColor,
            contentColor = inkColor,
            tonalElevation = 0.dp,
            shadowElevation = 10.dp,
        ) {
            LazyColumn(
                state = listState,
                modifier =
                    Modifier.fillMaxWidth()
                        .verticalFadeMask(
                            topFade = 18.dp,
                            bottomFade = 22.dp,
                            showTop = listState.canScrollBackward,
                            showBottom = listState.canScrollForward,
                        ),
                contentPadding = PaddingValues(vertical = 6.dp),
            ) {
                itemsIndexed(items = shownCommands, key = { _, command -> command }) {
                    index,
                    command ->
                    val meta = commandMeta(command, LocalEnglish.current)
                    CommandRow(
                        command = command,
                        highlightPrefix = shownQuery,
                        meta = meta,
                        inkColor = inkColor,
                        mutedColor = mutedColor,
                        accentColor = accentColor,
                        onClick = { select(command) },
                    )
                    if (index < shownCommands.lastIndex) {
                        HorizontalDivider(
                            modifier = Modifier.padding(horizontal = 12.dp),
                            thickness = 0.5.dp,
                            color = edgeColor.copy(alpha = 0.6f),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun CommandRow(
    command: String,
    highlightPrefix: String,
    meta: CommandMeta,
    inkColor: Color,
    mutedColor: Color,
    accentColor: Color,
    onClick: () -> Unit,
) {
    val matchLength =
        if (command.startsWith(highlightPrefix, ignoreCase = true)) {
            highlightPrefix.length.coerceAtMost(command.length)
        } else {
            0
        }

    val label = buildAnnotatedString {
        if (matchLength > 0) {
            withStyle(SpanStyle(color = accentColor, fontWeight = FontWeight.SemiBold)) {
                append(command.substring(0, matchLength))
            }
            withStyle(SpanStyle(color = inkColor, fontWeight = FontWeight.Medium)) {
                append(command.substring(matchLength))
            }
        } else {
            withStyle(SpanStyle(color = inkColor, fontWeight = FontWeight.Medium)) {
                append(command)
            }
        }
    }

    Row(
        modifier =
            Modifier.fillMaxWidth()
                .heightIn(min = 42.dp)
                .clickable(onClick = onClick)
                .padding(horizontal = 12.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(
            modifier =
                Modifier.size(28.dp)
                    .clip(RoundedCornerShape(8.dp))
                    .background(elevated)
                    .then(Modifier),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = meta.icon,
                contentDescription = null,
                tint = mutedColor,
                modifier = Modifier.size(15.dp),
            )
        }

        Text(
            text = label,
            fontFamily = FontFamily.Monospace,
            fontSize = 13.sp,
            maxLines = 1,
            softWrap = false,
        )

        Text(
            text = meta.description,
            color = mutedColor,
            fontSize = 12.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
    }
}

internal data class CommandMeta(val description: String, val icon: ImageVector)

internal fun commandMeta(command: String, en: Boolean = false): CommandMeta =
    when (command.lowercase()) {
        "/help" -> CommandMeta(tr(en, "Справка по командам", "Command help"), Icons.AutoMirrored.Rounded.HelpCenter)
        "/settings" -> CommandMeta(tr(en, "Настройки приложения", "App settings"), Icons.Rounded.Settings)
        "/context" -> CommandMeta(tr(en, "Контекст диалога", "Dialog context"), Icons.Rounded.Layers)
        "/usage" -> CommandMeta(tr(en, "Статистика и токены", "Usage & tokens"), Icons.Rounded.DataUsage)
        "/clear" -> CommandMeta(tr(en, "Начать новый чат", "Start a new chat"), Icons.Rounded.DeleteSweep)
        "/mode" -> CommandMeta(tr(en, "Режим работы", "Permission mode"), Icons.Rounded.Tune)
        "/resume" -> CommandMeta(tr(en, "Возобновить сессию", "Resume session"), Icons.Rounded.History)
        "/regenerate" -> CommandMeta(tr(en, "Повторить последний ответ", "Regenerate last reply"), Icons.Rounded.Refresh)
        "/tools" -> CommandMeta(tr(en, "Доступные инструменты", "Available tools"), Icons.Rounded.Build)
        "/model" -> CommandMeta(tr(en, "Модель подключения", "Active model"), Icons.Rounded.AutoAwesome)
        "/provider" -> CommandMeta(tr(en, "Выбрать провайдера", "Select provider"), Icons.Rounded.Cloud)
        "/theme" -> CommandMeta(tr(en, "Сменить тему", "Switch theme"), Icons.Rounded.Palette)
        "/effort" -> CommandMeta(tr(en, "Уровень рассуждений", "Reasoning effort"), Icons.Rounded.Bolt)
        "/sandbox" -> CommandMeta(tr(en, "Linux-песочница (дистрибутивы)", "Linux sandbox (distros)"), Icons.Rounded.Terminal)
        "/adb" -> CommandMeta(tr(en, "Расширение android_sh (Wireless ADB)", "Elevate android_sh (Wireless ADB)"), Icons.Rounded.Wifi)
        "/sh",
        "/terminal" -> CommandMeta(tr(en, "Интерактивный терминал (Linux / Android)", "Interactive terminal (Linux / Android)"), Icons.Rounded.Terminal)
        "/find" -> CommandMeta(tr(en, "Поиск по текущему чату", "Search current chat"), Icons.Rounded.History)
        "/doctor" -> CommandMeta(tr(en, "Диагностика API, песочницы и прав", "API, sandbox & permission diagnostics"), Icons.Rounded.Settings)
        "/tool-test" -> CommandMeta(tr(en, "Тест вызова инструментов модели", "Test model tool calling"), Icons.Rounded.Build)
        "/agents" -> CommandMeta(tr(en, "Субагенты", "Subagents"), Icons.Rounded.Terminal)
        "/mcp" -> CommandMeta(tr(en, "Серверы MCP", "MCP servers"), Icons.Rounded.Terminal)
        "/sampling" -> CommandMeta(tr(en, "Температура модели", "Model sampling"), Icons.Rounded.Terminal)
        "/goal" -> CommandMeta(tr(en, "Цель чата", "Session goal"), Icons.Rounded.Terminal)
        "/rewind" -> CommandMeta(tr(en, "Ветка от сообщения", "Rewind to message"), Icons.Rounded.Terminal)
        "/diff" -> CommandMeta(tr(en, "Изменения Git", "Git diff"), Icons.Rounded.Terminal)
        "/commit" -> CommandMeta(tr(en, "Запрос на коммит", "Commit changes"), Icons.Rounded.Terminal)
        "/prompt" -> CommandMeta(tr(en, "Системный промпт", "System prompt"), Icons.Rounded.Terminal)
        "/editor" -> CommandMeta(tr(en, "Редактор черновика", "Draft editor"), Icons.Rounded.Terminal)
        "/rules" -> CommandMeta(tr(en, "Правила проекта", "Project rules"), Icons.Rounded.Terminal)
        "/memory" -> CommandMeta(tr(en, "Память FlashAgent", "FlashAgent memory"), Icons.Rounded.Terminal)
        "/skills" -> CommandMeta(tr(en, "Доступные навыки", "Available skills"), Icons.Rounded.Terminal)
        "/tasks" -> CommandMeta(tr(en, "Операции в чате", "Chat tasks"), Icons.Rounded.Terminal)
        "/export" -> CommandMeta(tr(en, "Экспорт в Markdown", "Export Markdown"), Icons.Rounded.Terminal)
        "/notices" -> CommandMeta(tr(en, "Ошибки и отказы", "Notices & errors"), Icons.Rounded.Terminal)
        "/safe" -> CommandMeta(tr(en, "Безопасный режим чата", "Safe mode"), Icons.Rounded.Terminal)
        "/verbose" -> CommandMeta(tr(en, "Подробности операций", "Verbose tool output"), Icons.Rounded.Terminal)
        "/exit" -> CommandMeta(tr(en, "Свернуть приложение", "Minimize app"), Icons.Rounded.Terminal)
        "/whatsnew" -> CommandMeta(tr(en, "Что нового", "What's new"), Icons.Rounded.Terminal)
        "/compact" -> CommandMeta(tr(en, "Сжать контекст истории", "Compact conversation context"), Icons.Rounded.Terminal)
        "/orchestrator" -> CommandMeta(tr(en, "Планировщик и исполнитель", "Planner & executor"), Icons.Rounded.Groups)
        "/update" -> CommandMeta(tr(en, "Версии FlashAgent", "FlashAgent updates"), Icons.Rounded.Refresh)
        "/channel" -> CommandMeta(tr(en, "Канал выпусков", "Release channel"), Icons.Rounded.Tune)
        "/uninstall" -> CommandMeta(tr(en, "Управление приложением", "Manage app"), Icons.Rounded.Settings)
        "/migrate-memory" -> CommandMeta(tr(en, "Проверка старой памяти", "Check legacy memory"), Icons.Rounded.History)
        else -> CommandMeta(tr(en, "Команда", "Command"), Icons.Rounded.Terminal)
    }
