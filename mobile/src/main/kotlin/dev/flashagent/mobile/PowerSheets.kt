package dev.flashagent.mobile

import android.content.ClipData
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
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
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.toClipEntry
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

data class NoticeEntry(
    val timeMs: Long,
    val title: String,
    val detail: String = "",
    val error: Boolean = false,
)

@Composable
internal fun GoalSheet(vm: Demo, close: () -> Unit) {
    val en = LocalEnglish.current
    val chat = vm.chat
    val cfg = vm.config
    var draftGoal by remember(chat.goal) { mutableStateOf(chat.goal) }
    val stepsLabel = (cfg?.goalMaxSteps ?: 0).let { if (it <= 0) "∞" else tr(en, "$it шагов", "$it steps") }
    val minsLabel = (cfg?.goalMaxMinutes ?: 0).let { if (it <= 0) "∞" else tr(en, "$it мин", "$it min") }

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        FlashCard(backgroundColor = elevated, radius = FlashRadius.Control) {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 13.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Icon(Icons.Rounded.Flag, null, Modifier.size(18.dp), tint = accent)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
                    Text(tr(en, "Автономная цель (/goal)", "Autonomous goal (/goal)"), fontSize = 13.5.sp, fontWeight = FontWeight.Medium, color = ink)
                    Text(
                        tr(en, "Лимиты: $stepsLabel · $minsLabel", "Limits: $stepsLabel · $minsLabel"),
                        fontSize = 11.5.sp,
                        fontFamily = FontFamily.Monospace,
                        color = muted,
                    )
                }
                FlashPill(label = tr(en, "Лимиты", "Limits")) {
                    vm.settingsPage = "Goal"
                    vm.panel = Panel.Settings
                }
            }
        }

        FlashField(
            value = draftGoal,
            onValueChange = { draftGoal = it },
            label = tr(en, "Описание цели сессии", "Session goal description"),
            placeholder = tr(en, "Например: найди утечки памяти, исправь и прогони тесты…", "e.g. find memory leaks, fix them and run tests…"),
            singleLine = false,
            minLines = 4,
            maxLines = 8,
        )

        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (chat.goal.isNotBlank()) {
                FlashButton(
                    text = tr(en, "Сбросить", "Clear"),
                    primary = false,
                    danger = true,
                    modifier = Modifier.weight(1f),
                ) {
                    chat.goal = ""
                    vm.logNotice(tr(en, "Цель сброшена", "Goal cleared"))
                    close()
                }
            }
            FlashButton(
                text = tr(en, "Сохранить", "Save"),
                primary = false,
                enabled = draftGoal.isNotBlank(),
                modifier = Modifier.weight(1f),
            ) {
                chat.goal = draftGoal.trim().take(4000)
                vm.logNotice(tr(en, "Цель обновлена", "Goal updated"), chat.goal.take(90))
                close()
            }
        }

        FlashButton(
            text = tr(en, "Сохранить и запустить", "Save & run"),
            icon = Icons.Rounded.PlayArrow,
            primary = true,
            enabled = draftGoal.isNotBlank() && vm.active == null && !vm.compacting,
            modifier = Modifier.fillMaxWidth(),
        ) {
            if (vm.active != null || vm.compacting) return@FlashButton
            val clean = draftGoal.trim().take(4000)
            chat.goal = clean
            vm.logNotice(tr(en, "Запущена цель", "Goal started"), clean.take(90))
            close()
            vm.send(
                tr(
                    en,
                    "Выполни поставленную цель сессии шаг за шагом до полного результата:\n$clean",
                    "Complete the following session goal step by step until fully done:\n$clean",
                )
            )
        }
    }
}

@Composable
internal fun UsageSheet(vm: Demo) {
    val en = LocalEnglish.current
    val chat = vm.chat
    // Live calculation without stale remember keys so switching chats or streaming always updates.
    val allChats = (vm.history.toList() + chat).distinct()

    val cur = chat.totals()
    val curCachePct =
        if (cur.inputTokens > 0L)
            ((cur.cachedTokens * 100L) / cur.inputTokens).toInt().coerceIn(0, 100)
        else 0
    val curSpeeds = chat.turns.mapNotNull { it.tokensPerSecond }
    val avgSpeed = if (curSpeeds.isNotEmpty()) curSpeeds.average().toInt() else 0
    val ctxUsed = vm.contextUsedTokens
    val ctxCap = vm.contextWindow.toLong()
    val ctxPct = (vm.contextFill * 100f).toInt().coerceIn(0, 100)

    val liveTotal = allChats.fold(SessionTotals()) { acc, c -> acc + c.totals() }
    val total = liveTotal + vm.archivedStats

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        FlashSectionLabel(
            tr(en, "Текущий чат · ${vm.modelLabel}", "Current chat · ${vm.modelLabel}")
        )
        FlashCard(backgroundColor = elevated, radius = FlashRadius.Control) {
            Column(Modifier.fillMaxWidth().padding(13.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                UsageLine(
                    tr(en, "Окно контекста", "Context window"),
                    "${compactTok(ctxUsed)} / ${compactTok(ctxCap)} ($ctxPct%)",
                )
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            MetricCard(
                tr(en, "Вход (всего)", "Input (total)"),
                compactTok(cur.inputTokens),
                tr(en, "токенов", "tokens"),
                Modifier.weight(1f),
            )
            MetricCard(
                tr(en, "Выход (всего)", "Output (total)"),
                compactTok(cur.outputTokens),
                tr(en, "токенов", "tokens"),
                Modifier.weight(1f),
            )
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            MetricCard(
                tr(en, "Кэш", "Cache"),
                "$curCachePct%",
                compactTok(cur.cachedTokens),
                Modifier.weight(1f),
                tint = mint,
            )
            MetricCard(
                tr(en, "Скорость", "Speed"),
                if (avgSpeed > 0) tr(en, "$avgSpeed т/с", "$avgSpeed t/s") else "—",
                tr(en, "ходов: ${cur.turns}", "turns: ${cur.turns}"),
                Modifier.weight(1f),
                tint = accent,
            )
        }

        HorizontalDivider(color = edge)
        FlashSectionLabel(
            tr(
                en,
                "Всего за всё время (${total.chats} чатов)",
                "All time (${total.chats} chats)",
            )
        )
        FlashCard(backgroundColor = elevated, radius = FlashRadius.Control) {
            Column(Modifier.fillMaxWidth().padding(13.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                UsageLine(tr(en, "Сообщений / ходов", "Turns"), total.turns.toString())
                UsageLine(tr(en, "Выполнено действий", "Tool actions"), total.actions.toString())
                UsageLine(tr(en, "Входные токены", "Input tokens"), compactTok(total.inputTokens))
                UsageLine(tr(en, "Выходные токены", "Output tokens"), compactTok(total.outputTokens))
                UsageLine(tr(en, "Кэшировано", "Cached"), compactTok(total.cachedTokens))
                if (total.durationMs >= 1000L) {
                    val secs = total.durationMs / 1000L
                    val durText =
                        if (secs >= 3600L) tr(en, "${secs / 3600L}ч ${(secs % 3600L) / 60L}м", "${secs / 3600L}h ${(secs % 3600L) / 60L}m")
                        else if (secs >= 60L) tr(en, "${secs / 60L}м ${secs % 60L}с", "${secs / 60L}m ${secs % 60L}s")
                        else tr(en, "${secs}с", "${secs}s")
                    UsageLine(tr(en, "Время работы", "Active time"), durText)
                }
            }
        }
    }
}

@Composable
private fun MetricCard(
    label: String,
    value: String,
    sub: String,
    modifier: Modifier = Modifier,
    tint: Color = ink,
) {
    FlashCard(modifier = modifier, backgroundColor = elevated, radius = 14.dp) {
        Column(Modifier.padding(horizontal = 13.dp, vertical = 11.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(label, fontSize = 11.5.sp, color = muted)
            Text(
                value,
                fontSize = 19.sp,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.SemiBold,
                color = tint,
            )
            Text(sub, fontSize = 11.sp, color = muted)
        }
    }
}

@Composable
private fun UsageLine(label: String, value: String) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(label, fontSize = 13.sp, color = muted)
        Text(value, fontSize = 13.sp, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.Medium, color = ink)
    }
}

private fun compactTok(n: Long): String =
    when {
        n >= 1_000_000L -> "%.2fM".format(n / 1_000_000f)
        n >= 1_000L -> "%.1fk".format(n / 1_000f)
        else -> n.toString()
    }

private data class SkillEntry(
    val name: String,
    val description: String,
    val path: String,
    val global: Boolean,
    val body: String,
)

private fun loadSkills(workspacePath: String, filesDir: File): List<SkillEntry> {
    val result = mutableListOf<SkillEntry>()
    val roots = buildList {
        if (workspacePath.isNotBlank()) add(File(workspacePath, ".agents/skills") to false)
        add(File(filesDir, ".flashagent/skills") to true)
    }
    for ((dir, isGlobal) in roots) {
        if (!dir.isDirectory) continue
        dir.listFiles()?.filter { it.isDirectory }?.sortedBy { it.name.lowercase() }?.forEach { sub ->
            val md = File(sub, "SKILL.md")
            if (!md.isFile) return@forEach
            val text = runCatching { md.readText() }.getOrNull() ?: return@forEach
            var name = sub.name
            var desc = ""
            if (text.startsWith("---")) {
                val end = text.indexOf("\n---", 3)
                if (end > 3) {
                    val front = text.substring(3, end)
                    front.lineSequence().forEach { line ->
                        val k = line.substringBefore(':').trim().lowercase()
                        val v = line.substringAfter(':', "").trim().trim('"', '\'')
                        if (k == "name" && v.isNotBlank()) name = v
                        if (k == "description" && v.isNotBlank()) desc = v
                    }
                }
            }
            result += SkillEntry(name, desc, md.absolutePath, isGlobal, text)
        }
    }
    return result
}

@Composable
internal fun SkillsSheet(vm: Demo, close: () -> Unit) {
    val en = LocalEnglish.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val wsPath = vm.chat.project.path.ifBlank { vm.workspacePath }
    var refresh by remember { mutableIntStateOf(0) }
    var viewing by remember { mutableStateOf<SkillEntry?>(null) }
    var creating by remember { mutableStateOf(false) }

    val skills by
        produceState<List<SkillEntry>>(emptyList(), wsPath, refresh) {
            value = withContext(Dispatchers.IO) { loadSkills(wsPath, context.filesDir) }
        }

    if (creating) {
        var name by remember { mutableStateOf("") }
        var desc by remember { mutableStateOf("") }
        var body by remember { mutableStateOf("") }
        val slug = name.trim().lowercase().replace(Regex("[^a-z0-9._-]"), "-")
        val validSlug = slug.isNotEmpty() && slug != "." && slug != ".." && slug.any { it != '-' }
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            FlashBackHeader(tr(en, "Новый навык", "New skill"), "~/.flashagent/skills") { creating = false }
            FlashField(name, { name = it }, label = tr(en, "Название", "Name"), placeholder = "code-review", mono = true)
            FlashField(desc, { desc = it }, label = tr(en, "Краткое описание", "Short description"), placeholder = tr(en, "Как проверять PR и диффы", "How to review PRs and diffs"))
            FlashField(
                body,
                { body = it },
                label = tr(en, "Инструкция (SKILL.md)", "Instructions (SKILL.md)"),
                placeholder = tr(en, "Пошаговые правила для агента…", "Step-by-step rules for the agent…"),
                singleLine = false,
                minLines = 6,
                maxLines = 14,
            )
            FlashButton(
                text = tr(en, "Создать навык", "Create skill"),
                enabled = validSlug && body.isNotBlank(),
                modifier = Modifier.fillMaxWidth(),
            ) {
                if (!validSlug) return@FlashButton
                scope.launch(Dispatchers.IO) {
                    val dir = File(context.filesDir, ".flashagent/skills/$slug").apply { mkdirs() }
                    val content =
                        "---\nname: ${name.trim()}\ndescription: ${desc.trim()}\n---\n\n${body.trim()}\n"
                    File(dir, "SKILL.md").writeText(content)
                    withContext(Dispatchers.Main) {
                        creating = false
                        refresh++
                        vm.logNotice(tr(en, "Навык создан", "Skill created"), name.trim())
                    }
                }
            }
        }
        return
    }

    val open = viewing
    if (open != null) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            FlashBackHeader(open.name, displayPath(open.path)) { viewing = null }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FlashButton(
                    text = tr(en, "Использовать в чате", "Use in chat"),
                    icon = Icons.Rounded.AutoAwesome,
                    modifier = Modifier.weight(1f),
                ) {
                    val ref =
                        tr(
                            en,
                            "Используй навык «${open.name}» (${displayPath(open.path)}): ",
                            "Use skill \"${open.name}\" (${displayPath(open.path)}): ",
                        )
                    vm.chat.draft = if (vm.chat.draft.isBlank()) ref else "$ref\n${vm.chat.draft}"
                    close()
                }
                if (open.global) {
                    FlashButton(text = tr(en, "Удалить", "Delete"), primary = false, danger = true) {
                        File(open.path).parentFile?.deleteRecursively()
                        viewing = null
                        refresh++
                    }
                }
            }
            FlashCard(radius = FlashRadius.Code, backgroundColor = panel) {
                SelectionContainer {
                    Text(
                        open.body,
                        Modifier.padding(12.dp),
                        fontFamily = FontFamily.Monospace,
                        fontSize = 12.sp,
                        lineHeight = 18.sp,
                        color = ink,
                    )
                }
            }
        }
        return
    }

    Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
        if (skills.isEmpty()) {
            Text(
                tr(
                    en,
                    "Навыков пока нет. Ищутся в .agents/skills проекта и ~/.flashagent/skills.",
                    "No skills yet. Looked up in project .agents/skills and ~/.flashagent/skills.",
                ),
                fontSize = 13.5.sp,
                color = muted,
                lineHeight = 19.sp,
            )
        } else {
            skills.forEach { s ->
                FlashRow(
                    icon = Icons.Rounded.Extension,
                    title = s.name,
                    info = s.description.ifBlank { displayPath(s.path) },
                    trailing = if (s.global) "global" else "project",
                    showChevron = true,
                ) {
                    viewing = s
                }
            }
        }
        FlashButton(
            text = tr(en, "Создать навык", "Create skill"),
            primary = false,
            icon = Icons.Rounded.Add,
            modifier = Modifier.fillMaxWidth(),
        ) {
            creating = true
        }
    }
}

private data class McpServerItem(
    val name: String,
    val type: String,
    val target: String,
    val disabled: Boolean,
)

private fun mcpFile(filesDir: File): File =
    File(filesDir, ".flashagent/mcp.json").apply { parentFile?.mkdirs() }

private fun readMcpServers(file: File): List<McpServerItem> {
    if (!file.isFile) return emptyList()
    return runCatching {
        val root = JSONObject(file.readText())
        val map = root.optJSONObject("mcpServers") ?: return emptyList()
        val list = mutableListOf<McpServerItem>()
        val keys = map.keys()
        while (keys.hasNext()) {
            val k = keys.next()
            val entry = map.optJSONObject(k) ?: continue
            val url = entry.optString("url", "")
            val cmd = entry.optString("command", "")
            val args =
                entry.optJSONArray("args")?.let { arr ->
                    List(arr.length()) { arr.optString(it) }.joinToString(" ")
                }.orEmpty()
            val type = if (url.isNotBlank()) "http" else "stdio"
            val target = if (url.isNotBlank()) url else "$cmd $args".trim()
            list += McpServerItem(k, type, target, entry.optBoolean("disabled", false))
        }
        list.sortedBy { it.name.lowercase() }
    }.getOrDefault(emptyList())
}

@Composable
internal fun McpSheet(vm: Demo) {
    val en = LocalEnglish.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val file = remember { mcpFile(context.filesDir) }
    var refresh by remember { mutableIntStateOf(0) }
    var adding by remember { mutableStateOf(false) }
    var probingName by remember { mutableStateOf<String?>(null) }
    val probeResults = remember { mutableStateMapOf<String, Pair<Boolean, String>>() }

    val servers = remember(refresh) { readMcpServers(file) }

    fun mutate(block: (JSONObject) -> Unit) {
        val root =
            if (file.isFile) runCatching { JSONObject(file.readText()) }.getOrElse { JSONObject() }
            else JSONObject()
        val map = root.optJSONObject("mcpServers") ?: JSONObject().also { root.put("mcpServers", it) }
        block(map)
        file.writeText(root.toString(2))
        refresh++
    }

    if (adding) {
        var name by remember { mutableStateOf("") }
        var isHttp by remember { mutableStateOf(true) }
        var url by remember { mutableStateOf("https://") }
        var command by remember { mutableStateOf("") }
        var args by remember { mutableStateOf("") }
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            FlashBackHeader(tr(en, "Новый MCP-сервер", "New MCP server"), "~/.flashagent/mcp.json") { adding = false }
            FlashSegment(
                options = listOf(true to "HTTP / SSE", false to tr(en, "Команда (stdio)", "Command (stdio)")),
                selected = isHttp,
                onSelect = { isHttp = it },
            )
            FlashField(name, { name = it }, label = tr(en, "Имя сервера", "Server name"), placeholder = "context7", mono = true)
            if (isHttp) {
                FlashField(url, { url = it }, label = "URL", placeholder = "https://mcp.example.com", mono = true)
            } else {
                FlashField(command, { command = it }, label = tr(en, "Команда", "Command"), placeholder = "npx / uvx / python3", mono = true)
                FlashField(args, { args = it }, label = tr(en, "Аргументы (через пробел)", "Arguments (space-separated)"), placeholder = "-y @modelcontextprotocol/server-filesystem", mono = true)
            }
            val trimmedUrl = url.trim()
            val urlHostValid =
                (trimmedUrl.startsWith("http://", ignoreCase = true) ||
                    trimmedUrl.startsWith("https://", ignoreCase = true)) &&
                    trimmedUrl.substringAfter("://").substringBefore('/').substringBefore('?').substringBefore('#').isNotBlank()
            val valid = name.isNotBlank() && (if (isHttp) urlHostValid else command.isNotBlank())
            FlashButton(
                text = tr(en, "Сохранить сервер", "Save server"),
                enabled = valid,
                modifier = Modifier.fillMaxWidth(),
            ) {
                mutate { map ->
                    val obj = JSONObject()
                    if (isHttp) {
                        obj.put("type", "http")
                        obj.put("url", trimmedUrl)
                    } else {
                        obj.put("command", command.trim())
                        val parts = args.trim().split(Regex("\\s+")).filter { it.isNotBlank() }
                        if (parts.isNotEmpty()) obj.put("args", JSONArray(parts))
                    }
                    map.put(name.trim(), obj)
                }
                vm.logNotice(tr(en, "MCP-сервер добавлен", "MCP server added"), name.trim())
                adding = false
            }
        }
        return
    }

    Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
        Text(
            tr(
                en,
                "Конфиг ~/.flashagent/mcp.json (формат совместим с FlashAgent TUI).",
                "Config ~/.flashagent/mcp.json (compatible with FlashAgent TUI).",
            ),
            fontSize = 12.sp,
            color = muted,
        )
        if (servers.isEmpty()) {
            Text(tr(en, "Серверы MCP ещё не настроены.", "No MCP servers configured yet."), fontSize = 13.5.sp, color = muted)
        } else {
            servers.forEach { s ->
                val probe = probeResults[s.name]
                FlashCard(backgroundColor = elevated, radius = 14.dp) {
                    Column(
                        Modifier.fillMaxWidth().padding(horizontal = 13.dp, vertical = 11.dp),
                        verticalArrangement = Arrangement.spacedBy(7.dp),
                    ) {
                        Row(
                            Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                ) {
                                    Text(s.name, fontSize = 14.sp, fontWeight = FontWeight.Medium, color = ink)
                                    FlashBadge(s.type, muted)
                                }
                                Text(
                                    s.target,
                                    fontSize = 11.5.sp,
                                    fontFamily = FontFamily.Monospace,
                                    color = muted,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            FlashToggle(
                                checked = !s.disabled,
                                onCheckedChange = { enabled ->
                                    mutate { map ->
                                        map.optJSONObject(s.name)?.put("disabled", !enabled)
                                    }
                                },
                            )
                            Box(
                                Modifier.size(30.dp)
                                    .clip(CircleShape)
                                    .clickable { mutate { it.remove(s.name) } },
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(Icons.Rounded.DeleteOutline, tr(en, "Удалить", "Delete"), Modifier.size(16.dp), muted)
                            }
                        }
                        Row(
                            Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            FlashPill(
                                label = if (probingName == s.name) tr(en, "Проверяю…", "Testing…") else tr(en, "Тест", "Test"),
                                icon = Icons.Rounded.Science,
                            ) {
                                val agent = vm.androidAgent ?: return@FlashPill
                                if (probingName != null) return@FlashPill
                                probingName = s.name
                                scope.launch {
                                    val (ok, summary, tools) =
                                        runCatching {
                                            agent.mcpProbe(
                                                vm.chat.project.path.ifBlank { vm.workspacePath },
                                                s.name,
                                            )
                                        }.getOrElse { Triple(false, it.message ?: tr(en, "Ошибка", "Error"), emptyList()) }
                                    val detail =
                                        if (ok && tools.isNotEmpty())
                                            "$summary: ${tools.take(4).joinToString(", ")}"
                                        else summary
                                    probeResults[s.name] = ok to detail
                                    vm.logNotice("MCP ${s.name}", detail, error = !ok)
                                    probingName = null
                                }
                            }
                            if (probe != null) {
                                Text(
                                    probe.second,
                                    fontSize = 11.5.sp,
                                    color = if (probe.first) mint else MaterialTheme.colorScheme.error,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.weight(1f),
                                )
                            }
                        }
                    }
                }
            }
        }
        FlashButton(
            text = tr(en, "Добавить MCP-сервер", "Add MCP server"),
            primary = false,
            icon = Icons.Rounded.Add,
            modifier = Modifier.fillMaxWidth(),
        ) {
            adding = true
        }
    }
}

@Composable
internal fun NoticesSheet(vm: Demo) {
    val en = LocalEnglish.current
    val fmt = remember { SimpleDateFormat("HH:mm:ss", Locale.getDefault()) }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (vm.notices.isEmpty()) {
            Text(
                tr(
                    en,
                    "Журнал событий пуст. Здесь появляются ошибки API, результаты --tool-test и системные уведомления.",
                    "Event log is empty. API errors, --tool-test results and system notices appear here.",
                ),
                fontSize = 13.5.sp,
                color = muted,
                lineHeight = 19.sp,
            )
        } else {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                FlashPill(label = tr(en, "Очистить", "Clear"), icon = Icons.Rounded.DeleteSweep) {
                    vm.notices.clear()
                }
            }
            vm.notices.forEach { n ->
                FlashCard(
                    backgroundColor = if (n.error) MaterialTheme.colorScheme.error.copy(0.08f) else elevated,
                    borderColor = if (n.error) MaterialTheme.colorScheme.error.copy(0.35f) else edge,
                    radius = 12.dp,
                ) {
                    Column(Modifier.padding(11.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                n.title,
                                fontSize = 13.5.sp,
                                fontWeight = FontWeight.Medium,
                                color = if (n.error) MaterialTheme.colorScheme.error else ink,
                                modifier = Modifier.weight(1f),
                            )
                            Text(
                                fmt.format(Date(n.timeMs)),
                                fontSize = 11.sp,
                                fontFamily = FontFamily.Monospace,
                                color = muted,
                            )
                        }
                        if (n.detail.isNotBlank()) {
                            Text(n.detail, fontSize = 12.sp, color = muted, lineHeight = 17.sp)
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun EditorSheet(vm: Demo, send: (String) -> Unit, close: () -> Unit) {
    val en = LocalEnglish.current
    val chat = vm.chat
    val approxTokens = (chat.draft.length / 3.5f).toInt()
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                tr(
                    en,
                    "${chat.draft.length} симв. · ~$approxTokens ток.",
                    "${chat.draft.length} chars · ~$approxTokens tok.",
                ),
                fontSize = 12.sp,
                fontFamily = FontFamily.Monospace,
                color = muted,
            )
            if (chat.draft.isNotEmpty()) {
                FlashPill(label = tr(en, "Очистить", "Clear")) { chat.draft = "" }
            }
        }
        FlashField(
            value = chat.draft,
            onValueChange = { chat.draft = it },
            placeholder = tr(en, "Подробное описание задачи, логи, требования…", "Detailed task description, logs, requirements…"),
            singleLine = false,
            minLines = 10,
            maxLines = 22,
        )
        FlashButton(
            text = tr(en, "Отправить", "Send"),
            icon = Icons.Rounded.Bolt,
            enabled = vm.active == null && !vm.compacting && vm.canSend(),
            modifier = Modifier.fillMaxWidth(),
        ) {
            if (vm.active != null || vm.compacting) return@FlashButton
            val text = chat.draft
            close()
            send(text)
        }
    }
}

@Composable
internal fun PromptTierSheet(vm: Demo, close: () -> Unit) {
    val en = LocalEnglish.current
    val tiers =
        listOf(
            Triple("auto", tr(en, "Авто", "Auto"), tr(en, "Подбирает подробность под локальную или облачную модель", "Matches detail level to local or cloud model")),
            Triple("compact", tr(en, "Компактный", "Compact"), tr(en, "Минимум системного текста — экономит контекст малых моделей", "Minimal system text — saves context on smaller models")),
            Triple("standard", tr(en, "Стандартный", "Standard"), tr(en, "Баланс правил, инструментов и объёма", "Balanced rules, tools and length")),
            Triple("full", tr(en, "Полный", "Full"), tr(en, "Максимально подробные инструкции для флагманских моделей", "Full detailed instructions for flagship models")),
        )
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        tiers.forEach { (id, title, info) ->
            FlashRow(
                icon = Icons.Rounded.Tune,
                title = title,
                info = info,
                trailing = id,
                selected = vm.promptTier.equals(id, ignoreCase = true),
            ) {
                vm.promptTier = id
                vm.logNotice(tr(en, "Системный промпт · $title", "System prompt · $title"))
                close()
            }
        }
    }
}

private data class DoctorCheck(
    val title: String,
    val detail: String,
    val ok: Boolean,
    val actionLabel: String? = null,
    val action: (() -> Unit)? = null,
)

@Composable
internal fun DoctorSheet(vm: Demo, close: () -> Unit) {
    val en = LocalEnglish.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val sandbox = remember { LinuxSandbox(context) }
    var apiLatency by remember { mutableStateOf<String?>(null) }
    var apiOk by remember { mutableStateOf<Boolean?>(null) }
    var probing by remember { mutableStateOf(false) }
    var testing by remember { mutableStateOf(false) }

    LaunchedEffect(vm.activeConnection?.url, vm.activeConnection?.model) {
        val agent = vm.androidAgent ?: return@LaunchedEffect
        val conn = vm.activeConnection ?: return@LaunchedEffect
        probing = true
        val start = System.currentTimeMillis()
        runCatching {
            val res = agent.discover(conn.protocol, conn.url, conn.key, conn.userAgent, conn.provider)
            val ms = (System.currentTimeMillis() - start).coerceAtLeast(1L)
            apiOk = true
            apiLatency = tr(en, "${ms} мс · моделей: ${res.models.size}", "${ms} ms · models: ${res.models.size}")
        }.onFailure {
            apiOk = false
            apiLatency = it.message ?: tr(en, "Нет ответа", "No response")
        }
        probing = false
    }

    val wsPath = vm.chat.project.path.ifBlank { vm.workspacePath }
    val wsDir = remember(wsPath) { File(wsPath.ifBlank { File(context.filesDir, "workspaces/default").absolutePath }) }
    val hasAllFiles =
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.R)
            android.os.Environment.isExternalStorageManager()
        else true
    val freeGb = remember { runCatching { context.filesDir.usableSpace / (1024f * 1024f * 1024f) }.getOrDefault(0f) }

    val version = androidx.compose.ui.res.stringResource(R.string.app_version)
    val checks =
        listOf(
            DoctorCheck(
                title = tr(en, "Ядро Rust (JNI)", "Rust core (JNI)"),
                detail = if (vm.androidAgent != null) tr(en, "Активно · flashagent-core $version", "Active · flashagent-core $version") else tr(en, "Не инициализировано", "Not initialized"),
                ok = vm.androidAgent != null,
            ),
            DoctorCheck(
                title = tr(en, "Провайдер · ${vm.providerName}", "Provider · ${vm.providerName}"),
                detail =
                    when {
                        probing -> tr(en, "Проверяю ${vm.activeConnection?.url.orEmpty()}…", "Checking ${vm.activeConnection?.url.orEmpty()}…")
                        apiLatency != null -> "${vm.modelLabel} · $apiLatency"
                        else -> vm.modelLabel
                    },
                ok = apiOk ?: (vm.activeConnection != null),
                actionLabel = if (apiOk == false) "API" else null,
                action = { vm.panel = Panel.Providers },
            ),
            DoctorCheck(
                title = tr(en, "${vm.activeDistroName} Linux (песочница)", "${vm.activeDistroName} Linux (proot)"),
                detail = if (sandbox.isInstalled) tr(en, "Установлена · ${sandbox.arch} · полные права", "Installed · ${sandbox.arch} · full access") else tr(en, "Не установлена (/system/bin/sh)", "Not installed (/system/bin/sh)"),
                ok = sandbox.isInstalled,
                actionLabel = if (!sandbox.isInstalled) tr(en, "Установить", "Install") else tr(en, "Терминал", "Terminal"),
                action = {
                    if (sandbox.isInstalled) {
                        val ws = vm.chat.project.path.ifBlank { vm.workspacePath }
                        vm.panel = null
                        TerminalActivity.launch(context, ws, vm.activeDistroId)
                    } else {
                        vm.panel = Panel.Sandbox
                    }
                },
            ),
            DoctorCheck(
                title = tr(en, "Фоновая работа (батарея)", "Background battery mode"),
                detail =
                    if (PermissionsHelper.isBatteryUnrestricted(context))
                        tr(en, "Без ограничений · долгие задачи не усыпляются", "Unrestricted · long tasks stay alive")
                    else
                        tr(en, "Оптимизируется Android Doze · возможны обрывы", "Optimized by Android Doze · may pause long tasks"),
                ok = PermissionsHelper.isBatteryUnrestricted(context),
                actionLabel = if (!PermissionsHelper.isBatteryUnrestricted(context)) tr(en, "Разрешить", "Allow") else null,
                action = { PermissionsHelper.requestIgnoreBatteryOptimizations(context) },
            ),
            DoctorCheck(
                title = tr(en, "Доступ ко всем файлам (~)", "All files access (~)"),
                detail = if (hasAllFiles) tr(en, "Выдан · полный доступ к ~/...", "Granted · full access to ~/...") else tr(en, "Не выдан — доступны только внутренние папки", "Not granted — only app-internal folders accessible"),
                ok = hasAllFiles,
                actionLabel = if (!hasAllFiles) tr(en, "Выдать", "Grant") else null,
                action = { vm.panel = Panel.Projects },
            ),
            DoctorCheck(
                title = tr(en, "Рабочая папка", "Workspace folder"),
                detail =
                    run {
                        val freeText = "%.1f".format(freeGb)
                        val p = displayPath(wsDir.absolutePath)
                        tr(en, "$p · свободно $freeText ГБ", "$p · $freeText GB free")
                    },
                ok = wsDir.isDirectory && wsDir.canWrite(),
                actionLabel = tr(en, "Папка", "Folder"),
                action = { vm.panel = Panel.Projects },
            ),
        )

    Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
        checks.forEach { c ->
            FlashCard(backgroundColor = elevated, radius = 14.dp) {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 13.dp, vertical = 11.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Icon(
                        if (c.ok) Icons.Rounded.CheckCircle else Icons.Rounded.WarningAmber,
                        null,
                        Modifier.size(18.dp),
                        tint = if (c.ok) mint else warn,
                    )
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(c.title, fontSize = 13.5.sp, fontWeight = FontWeight.Medium, color = ink)
                        Text(c.detail, fontSize = 11.5.sp, color = muted, lineHeight = 16.sp)
                    }
                    if (c.actionLabel != null && c.action != null) {
                        FlashPill(label = c.actionLabel, onClick = c.action)
                    }
                }
            }
        }
        FlashButton(
            text = if (testing) tr(en, "Проверяю…", "Testing…") else tr(en, "Проверить инструменты", "Run tool test"),
            primary = false,
            loading = testing,
            enabled = !testing && vm.androidAgent != null,
            icon = Icons.Rounded.Science,
            modifier = Modifier.fillMaxWidth(),
        ) {
            val agent = vm.androidAgent ?: return@FlashButton
            if (testing) return@FlashButton
            testing = true
            scope.launch {
                val res = runCatching { agent.runToolTest() }.getOrElse { false to (it.message ?: tr(en, "Ошибка", "Error")) }
                val summary = localizeNativeMessage(res.second, en)
                vm.logNotice(tr(en, "Тест инструментов", "Tool test"), summary, error = !res.first)
                Toast.makeText(context, summary, Toast.LENGTH_LONG).show()
                testing = false
            }
        }
    }
}
