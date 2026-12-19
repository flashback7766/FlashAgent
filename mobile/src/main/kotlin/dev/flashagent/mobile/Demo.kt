package dev.flashagent.mobile

import android.content.Context
import androidx.compose.runtime.*
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch

enum class Panel(val title: String) {
    Models("Выбор модели"),
    Providers("Провайдеры"),
    Sandbox("Linux-песочница"),
    Adb("Wireless ADB"),
    Terminal("Терминал"),
    Projects("Папка проекта"),
    Settings("Настройки"),
    Files("Добавить в контекст"),
    Workspace("Файлы проекта"),
    Mode("Режим работы"),
    Context("Контекст"),
    Usage("Расход токенов"),
    Effort("Уровень рассуждения"),
    Tools("Инструменты"),
    Diff("Изменения Git"),
    Memory("Память FlashAgent"),
    Rules("Правила проекта"),
    Export("Экспорт в Markdown"),
    Agents("Субагенты"),
    Goal("Цель сессии"),
    Skills("Навыки (/skills)"),
    Mcp("Серверы MCP"),
    Notices("Журнал событий"),
    Editor("Редактор запроса"),
    Prompt("Системный промпт"),
    Doctor("Диагностика"),
    Help("Команды FlashAgent"),
}

enum class Mode(val title: String, val info: String) {
    Manual("С подтверждением", "Запрашивать подтверждение для каждой правки и команды."),
    Plan("Планирование", "Только чтение и анализ. Правки и команды отключены."),
    Auto("Автоправки", "Правки применяются сразу, команды — после подтверждения."),
    AcceptAll(
        "Автокоманды",
        "Accept All · Фильтр FlashAgent останавливает только потенциально опасные команды.",
    ),
    Yolo("YOLO", "Все правки и команды выполняются без подтверждений."),
}

data class Project(
    val name: String,
    val path: String = "",
    val connection: Connection? = null,
) {
    val branch: String
        get() = path.ifBlank { "workspace" }

    val displayName: String
        get() =
            if (displayPath(path) == "~" || (name == "0" && (path.isBlank() || path.endsWith("/0")))) "~"
            else name
}

internal val defaultProject = Project("default", "")

enum class Stage {
    Search,
    Read,
    Stream,
    Approval,
    Applied,
    Denied,
    Reverted,
    Done,
    Stopped,
    Failed,
}

sealed interface FeedPart

class Direction(val text: String) : FeedPart

class ReasoningBlock(val startedAtMs: Long = System.currentTimeMillis()) : FeedPart {
    var value by mutableStateOf("")
    var finishedAtMs by mutableLongStateOf(0L)
}

class Passage : FeedPart {
    var value by mutableStateOf("")
}

class Inspections(val startedAtMs: Long = System.currentTimeMillis()) : FeedPart {
    val items = mutableStateListOf<AgentAction>()
    var finishedAtMs by mutableLongStateOf(0L)
}

class RoleTransition(
    val role: String,
    val model: String,
    val effort: String,
) : FeedPart

internal const val CONTINUATION_PREFIX = "Продолжи выполнение предыдущей задачи с места остановки."
internal const val CONTINUATION_PREFIX_EN = "Continue the previous task from where it stopped."
internal var appLanguageEnglish by mutableStateOf(resolveEnglish("auto"))

class Turn(
    val prompt: String,
    val file: String?,
    val model: String,
    val mode: Mode,
    val image: String? = null,
    val document: String? = null,
    val id: String = java.util.UUID.randomUUID().toString(),
) {
    val children = mutableStateMapOf<String, AgentEvent.Child>()
    val feed = mutableStateListOf<FeedPart>()
    var variants by mutableStateOf<List<Turn>>(emptyList())
    val canRetry: Boolean
        get() = !busy

    val actions = mutableStateListOf<AgentAction>()
    var inputTokens by mutableLongStateOf(0L)
    var outputTokens by mutableLongStateOf(0L)
    var cachedTokens by mutableLongStateOf(0L)
    // Latest parent-role (planner) request prompt/completion size for true context window tracking.
    var lastPromptTokens by mutableLongStateOf(0L)
    var lastOutputTokens by mutableLongStateOf(0L)
    var activeRole by mutableStateOf("planner")
    var startedAtMs: Long = 0L
    var durationMs by mutableLongStateOf(0L)
    val tokensPerSecond: Int?
        get() =
            if (durationMs >= 200L && outputTokens >= 10L)
                (outputTokens * 1000L / durationMs).toInt().coerceAtLeast(1)
            else null
    var step by mutableIntStateOf(0)
    var queued by mutableStateOf<String?>(null)
    private val captions = mutableMapOf<String, AgentEvent.Caption>()
    val historyPrompt
        get() =
            (listOf(prompt.ifBlank { file ?: "[image]" }) + feed.filterIsInstance<Direction>().map { it.text })
                .joinToString("\n")

    var progress by mutableStateOf(tr(appLanguageEnglish, "Жду ответ", "Waiting for response"))
    internal var request: AgentRequest? = null

    fun receive(event: AgentEvent) {
        when (event) {
            is AgentEvent.Child -> children[event.id] = event
            is AgentEvent.Usage -> {
                val inp = event.input.coerceAtLeast(0L)
                val out = event.output.coerceAtLeast(0L)
                val rawCached = event.cached.coerceAtLeast(0L)
                val cached = if (inp > 0L) rawCached.coerceAtMost(inp) else rawCached
                inputTokens += inp
                outputTokens += out
                cachedTokens += cached
                val isParentRole =
                    if (event.role.isNotEmpty()) event.role.equals("planner", ignoreCase = true)
                    else !activeRole.equals("executor", ignoreCase = true)
                if (isParentRole && inp > 0L) {
                    lastPromptTokens = inp
                    lastOutputTokens = out
                }
            }
            is AgentEvent.Caption -> captions[event.call] = event
            is AgentEvent.Step -> step = event.number
            is AgentEvent.Steered ->
                if (queued == event.value) {
                    sealTrailingReasoning()
                    feed.add(Direction(event.value))
                    queued = null
                }
            is AgentEvent.RoleSwitch -> {
                sealTrailingReasoning()
                activeRole = event.role.lowercase().ifBlank { "planner" }
                val lastRole = feed.filterIsInstance<RoleTransition>().lastOrNull()
                if (lastRole == null || !lastRole.role.equals(event.role, ignoreCase = true) || lastRole.model != event.model) {
                    feed.add(RoleTransition(event.role, event.model, event.effort))
                }
                progress =
                    if (event.role.equals("executor", ignoreCase = true)) {
                        tr(appLanguageEnglish, "Исполнитель работает", "Executor working")
                    } else {
                        tr(appLanguageEnglish, "Планировщик думает", "Planner thinking")
                    }
            }
            is AgentEvent.Phase -> {
                progress =
                    when {
                        event.phase == "thinking" -> tr(appLanguageEnglish, "Обдумываю", "Thinking")
                        event.tool == "edit" -> tr(appLanguageEnglish, "Готовлю правку", "Preparing edit")
                        event.tool == "run_shell" -> tr(appLanguageEnglish, "Готовлю команду", "Preparing command")
                        else -> tr(appLanguageEnglish, "Изучаю проект", "Exploring project")
                    }
                stage = Stage.Search
            }
            is AgentEvent.Reasoning -> {
                if (event.delta.isEmpty()) return
                val now = System.currentTimeMillis()
                val block =
                    feed.lastOrNull() as? ReasoningBlock ?: ReasoningBlock(now).also { feed.add(it) }
                block.value += event.delta
                block.finishedAtMs = now
                progress =
                    if (activeRole.equals("executor", ignoreCase = true)) {
                        tr(appLanguageEnglish, "Исполнитель работает", "Executor working")
                    } else {
                        tr(appLanguageEnglish, "Думаю", "Thinking")
                    }
                if (stage != Stage.Approval) stage = Stage.Search
            }
            is AgentEvent.Text -> {
                if (event.delta.isEmpty()) return
                sealTrailingReasoning()
                val segment =
                    feed.lastOrNull() as? Passage
                        ?: Passage().also {
                            if (text.isNotBlank()) text += "\n\n"
                            feed.add(it)
                        }
                segment.value += event.delta
                text += event.delta
                stage = Stage.Stream
            }
            is AgentEvent.Start -> {
                val now = System.currentTimeMillis()
                sealTrailingReasoning(now)
                stage = Stage.Read
                val action = AgentAction(event.id, event.tool, event.details, event.cwd, startedAtMs = now)
                val caption = captions.remove(event.call)
                action.caption = event.header.trim().ifBlank { caption?.title.orEmpty() }
                actions.add(action)
                if (
                    event.tool == "edit" ||
                        event.tool == "run_shell" ||
                        event.tool == "android_sh" ||
                        event.tool == "spawn_agent" ||
                        event.tool == "delegate_execution" ||
                        event.tool == "escalate_to_planner"
                ) {
                    feed.add(action)
                } else {
                    val group =
                        (feed.lastOrNull() as? Inspections)?.takeIf { caption?.fold != false }
                            ?: Inspections(now).also { feed.add(it) }
                    group.items.add(action)
                }
            }
            is AgentEvent.Review -> {
                val action = actions.lastOrNull { it.id == event.id } ?: return
                action.diff = event.diff
                action.token = event.token
                if (event.token != null) stage = Stage.Approval
            }
            is AgentEvent.Denied -> {
                val now = System.currentTimeMillis()
                val action = actions.lastOrNull { it.id == event.id } ?: return
                action.declined = true
                action.finishedAtMs = now
                updateInspectionEnd(action, now)
            }
            is AgentEvent.End -> {
                val now = System.currentTimeMillis()
                val action = actions.lastOrNull { it.id == event.id } ?: return
                action.token = null
                action.output = event.output
                action.failed = event.failed
                action.unchanged = event.unchanged
                action.finishedAtMs = now
                updateInspectionEnd(action, now)
                progress = tr(appLanguageEnglish, "Продолжаю", "Continuing")
                stage = Stage.Search
            }
        }
    }

    private fun sealTrailingReasoning(now: Long = System.currentTimeMillis()) {
        val last = feed.lastOrNull() as? ReasoningBlock ?: return
        if (last.finishedAtMs <= 0L) last.finishedAtMs = now
    }

    private fun updateInspectionEnd(action: AgentAction, now: Long) {
        val group = feed.lastOrNull { it is Inspections && it.items.any { a -> a === action } } as? Inspections
        if (group != null && now > group.finishedAtMs) {
            group.finishedAtMs = now
        }
    }

    fun sealWork(now: Long = System.currentTimeMillis()) {
        for (part in feed) {
            when (part) {
                is ReasoningBlock -> if (part.startedAtMs > 0L && part.finishedAtMs <= 0L) part.finishedAtMs = now
                is AgentAction -> if (part.startedAtMs > 0L && part.finishedAtMs <= 0L) part.finishedAtMs = now
                is Inspections -> {
                    var sealedAny = false
                    for (item in part.items) {
                        if (item.startedAtMs > 0L && item.finishedAtMs <= 0L) {
                            item.finishedAtMs = now
                            sealedAny = true
                        }
                    }
                    if (part.startedAtMs > 0L && (part.finishedAtMs <= 0L || (sealedAny && now > part.finishedAtMs))) {
                        part.finishedAtMs = now
                    }
                }
                else -> Unit
            }
        }
    }

    fun detach() {
        request?.answers?.close()
        request = null
        actions.forEach { it.token = null }
    }

    var stage by mutableStateOf(Stage.Search)
    var text by mutableStateOf("")
    var failure by mutableStateOf<String?>(null)
    val isContinuation: Boolean
        get() = prompt.startsWith(CONTINUATION_PREFIX) || prompt.startsWith(CONTINUATION_PREFIX_EN)
    val title
        get() =
            if (isContinuation) tr(appLanguageEnglish, "Продолжение задачи", "Continued task")
            else prompt.ifBlank { file ?: tr(appLanguageEnglish, "Фото", "Photo") }

    var photoOnly = false
        internal set

    val busy
        get() = stage <= Stage.Approval
}

class Chat(var project: Project, val session: String = "fa-" + java.util.UUID.randomUUID()) {
    var delegate by mutableStateOf(false)
    var goal by mutableStateOf("")
    var temperature by mutableStateOf<Float?>(null)
    var verbose by mutableStateOf(false)
    var effort by mutableStateOf("auto")
    var permission by mutableStateOf(Mode.Manual)
    val turns = mutableStateListOf<Turn>()
    val compactions = mutableStateListOf<CompactionRecord>()
    var draft by mutableStateOf("")
    var image by mutableStateOf<String?>(null)
    var attachment by mutableStateOf<String?>(null)
    var document by mutableStateOf<String?>(null)
    var pinned by mutableStateOf(false)
    var customTitle by mutableStateOf("")
    val displayTitle: String
        get() =
            customTitle.ifBlank {
                turns.firstOrNull()?.title
                    ?: draft.ifBlank { attachment ?: tr(appLanguageEnglish, "Черновик", "Draft") }
            }
    val activeCompactionSummary: String
        get() = compactions.lastOrNull { it.state == CompactionState.Done }?.summary.orEmpty()
    val compactedAfterTurnId: String?
        get() = compactions.lastOrNull { it.state == CompactionState.Done }?.afterTurnId
}

enum class CompactionState {
    Started,
    Done,
    Failed,
}

class CompactionRecord(
    val afterTurnId: String,
    val focus: String = "",
    val startedAtMs: Long = System.currentTimeMillis(),
) {
    var state by mutableStateOf(CompactionState.Started)
    var summary by mutableStateOf("")
    var error by mutableStateOf<String?>(null)
    var windowBefore by mutableLongStateOf(0L)
    var windowAfter by mutableLongStateOf(0L)
    var inputTokens by mutableLongStateOf(0L)
    var outputTokens by mutableLongStateOf(0L)
}

data class SessionTotals(
    val chats: Int = 0,
    val turns: Int = 0,
    val actions: Int = 0,
    val inputTokens: Long = 0L,
    val outputTokens: Long = 0L,
    val cachedTokens: Long = 0L,
    val durationMs: Long = 0L,
) {
    operator fun plus(other: SessionTotals) =
        SessionTotals(
            chats = chats + other.chats,
            turns = turns + other.turns,
            actions = actions + other.actions,
            inputTokens = inputTokens + other.inputTokens,
            outputTokens = outputTokens + other.outputTokens,
            cachedTokens = cachedTokens + other.cachedTokens,
            durationMs = durationMs + other.durationMs,
        )
}

internal fun Chat.totals(): SessionTotals {
    val compIn = compactions.sumOf { it.inputTokens }
    val compOut = compactions.sumOf { it.outputTokens }
    return SessionTotals(
        chats = if (turns.isNotEmpty()) 1 else 0,
        turns = turns.size,
        actions = turns.sumOf { it.actions.size },
        inputTokens = turns.sumOf { it.inputTokens } + compIn,
        outputTokens = turns.sumOf { it.outputTokens } + compOut,
        cachedTokens = turns.sumOf { it.cachedTokens },
        durationMs = turns.sumOf { it.durationMs },
    )
}

class Demo : ViewModel() {
    internal var storage: ChatStorage? = null
    internal var onPersistStats: ((SessionTotals) -> Unit)? = null
    var archivedStats by mutableStateOf(SessionTotals())
    var agentTurn: Turn? = null
    var showHistory by mutableStateOf(false)
    lateinit var client: AgentClient
    var commands by mutableStateOf(emptyList<String>())
    var efforts by mutableStateOf(listOf("auto", "off", "low", "medium", "high", "max"))
    var presets by mutableStateOf(emptyList<BackendPresetInfo>())
    var config by mutableStateOf<AppConfigState?>(null)
    var sandboxInstalled by mutableStateOf(false)
    var activeDistroId by mutableStateOf("alpine")
    var activeDistroName by mutableStateOf("Alpine")
    private val _languageMode = mutableStateOf("auto")
    var languageMode: String
        get() = _languageMode.value
        set(value) {
            _languageMode.value = value
            val en = resolveEnglish(value)
            appLanguageEnglish = en
            androidAgent?.useEnglish = en
            AgentForegroundService.useEnglish = en
        }
    val isEnglish: Boolean
        get() = resolveEnglish(languageMode)
    var voiceEngine by mutableStateOf("whisper")
    var voiceLanguage by mutableStateOf("auto")
    var whisperUrl by mutableStateOf("")
    var whisperModel by mutableStateOf("ggml-tiny.bin")
    val discoveredModels = mutableStateMapOf<String, List<DiscoveredModelInfo>>()
    var ready by mutableStateOf(false)
    var savedPhone by mutableStateOf<Connection?>(null)
    var workspacePath by mutableStateOf("")
    var forceWizard by mutableStateOf(false)
    var permissionsPrompted by mutableStateOf(false)
    var showPermissionsSheet by mutableStateOf(false)
    var showMascot by mutableStateOf(true)
    var showTokens by mutableStateOf(true)
    var showTips by mutableStateOf(true)
    var contextWindow by mutableIntStateOf(128_000)

    val contextUsedTokens: Long
        get() {
            val doneCompaction = chat.compactions.lastOrNull { it.state == CompactionState.Done }
            val startIndex =
                doneCompaction?.afterTurnId?.let { id ->
                    val idx = chat.turns.indexOfFirst { it.id == id }
                    if (idx >= 0) idx + 1 else 0
                } ?: 0
            val recentTurns =
                if (startIndex in 0..chat.turns.size) chat.turns.subList(startIndex, chat.turns.size)
                else emptyList()
            // Match TUI: context window is the latest planner request's prompt (never the sum of all steps).
            val latest = recentTurns.lastOrNull { it.lastPromptTokens > 0L }
            if (latest != null) {
                val afterIdx = recentTurns.indexOf(latest)
                val tailTurns =
                    if (afterIdx >= 0 && afterIdx + 1 < recentTurns.size)
                        recentTurns.subList(afterIdx + 1, recentTurns.size)
                    else emptyList()
                val tailChars =
                    tailTurns.sumOf { it.prompt.length + it.text.length } + chat.draft.length
                return latest.lastPromptTokens + latest.lastOutputTokens + (tailChars / 4L)
            }
            val tailChars = recentTurns.sumOf { it.prompt.length + it.text.length } + chat.draft.length
            val base = doneCompaction?.windowAfter ?: 0L
            return base + (tailChars / 4L)
        }

    val contextFill: Float
        get() =
            if (contextWindow <= 0) 0f
            else (contextUsedTokens.toFloat() / contextWindow.toFloat()).coerceIn(0f, 1f)

    val setupRequired: Boolean
        get() =
            forceWizard ||
                (config?.setupCompleted != true && savedPhone == null && chat.project.connection == null)

    fun patchConfig(block: org.json.JSONObject.() -> Unit) {
        val agent = androidAgent ?: return
        val patch = org.json.JSONObject().apply(block)
        viewModelScope.launch {
            runCatching { applyConfig(agent.configPatch(patch)) }
                .onFailure { e ->
                    val detail = e.message?.takeIf { it.isNotBlank() } ?: e::class.java.simpleName
                    logNotice(
                        tr(isEnglish, "Не удалось сохранить настройку", "Failed to save setting"),
                        detail,
                        error = true,
                    )
                }
        }
    }

    val androidAgent: AndroidAgent?
        get() = if (::client.isInitialized) client as? AndroidAgent else null

    private var lastEffortsConnKey: String? = null

    private fun effortsConnKey(conn: Connection): String =
        "${conn.provider}|${conn.url}|${conn.model}|${conn.protocol}"

    fun refreshSandbox() {
        val sb = androidAgent?.sandbox
        sandboxInstalled = sb?.isInstalled == true
        activeDistroId = sb?.activeDistro?.id ?: "alpine"
        activeDistroName = sb?.activeDistro?.shortName ?: "Alpine"
    }

    fun restore(context: Context) {
        val agent = androidAgent
        agent?.useEnglish = isEnglish
        AgentForegroundService.useEnglish = isEnglish
        if (agent != null && workspacePath.isBlank()) {
            workspacePath = agent.defaultWorkspace().absolutePath
        }
        refreshSandbox()
        val store = ChatStorage(context)
        storage = store
        val storageRestored = kotlinx.coroutines.CompletableDeferred<Unit>()
        viewModelScope.launch {
            try {
                store.run(this@Demo) {
                    if (!storageRestored.isCompleted) storageRestored.complete(Unit)
                }
            } finally {
                if (!storageRestored.isCompleted) storageRestored.complete(Unit)
            }
        }
        viewModelScope.launch {
            if (agent == null) return@launch
            storageRestored.await()
            try {
                val catalog = agent.catalog()
                commands = catalog.first
                if (catalog.second.isNotEmpty()) efforts = catalog.second
            } catch (_: Exception) {} catch (_: LinkageError) {}
            try {
                presets = agent.presets()
            } catch (_: Exception) {} catch (_: LinkageError) {}
            try {
                applyConfig(agent.configGet())
            } catch (_: Exception) {} catch (_: LinkageError) {}
        }
    }

    fun applyConfig(cfg: AppConfigState) {
        config = cfg
        safeMode = cfg.safeMode
        yoloUnlocked = cfg.yoloEnabled
        showMascot = cfg.showMascot
        showTokens = cfg.showTokens
        showTips = cfg.showTips
        motion = cfg.animations
        if (cfg.interfaceLanguage.isNotBlank()) {
            languageMode = cfg.interfaceLanguage
        }
        if (cfg.setupCompleted && cfg.activeModel.isNotBlank()) {
            forceWizard = false
            val active = cfg.providers.firstOrNull { it.active }
            val conn =
                Connection(
                    engine = Engine.Phone,
                    model = cfg.activeModel,
                    provider = cfg.activeProvider.ifBlank { "FlashAgent" },
                    url = cfg.activeUrl,
                    key = "", // Rust loads key directly from AppConfig on disk
                    protocol = cfg.activeProtocol,
                    userAgent = active?.userAgent.orEmpty(),
                )
            val prevConn = savedPhone ?: chat.project.connection
            val connKey = effortsConnKey(conn)
            val connChanged =
                lastEffortsConnKey != connKey &&
                    (lastEffortsConnKey == null ||
                        prevConn == null ||
                        effortsConnKey(prevConn) != connKey)
            savedPhone = conn
            val wsPath =
                chat.project.path.ifBlank {
                    workspacePath.ifBlank { androidAgent?.defaultWorkspace()?.absolutePath.orEmpty() }
                }
            val wsName = File(wsPath).name.ifBlank { "default" }
            chat.project = Project(wsName, wsPath, conn)
            if (chat.effort.isBlank() || chat.effort == "auto") {
                chat.effort = cfg.effort.ifBlank { "auto" }
            }
            if (connChanged) {
                refreshEfforts(conn)
            }
        }
    }

    val modelDisplayNames = mutableStateMapOf<String, String>()

    fun loadModelDisplayNames(json: String?) {
        if (json.isNullOrBlank()) return
        runCatching {
            val obj = org.json.JSONObject(json)
            val keys = obj.keys()
            while (keys.hasNext()) {
                val k = keys.next()
                val v = obj.optString(k, "").trim()
                if (k.isNotBlank() && v.isNotBlank()) modelDisplayNames[k] = v
            }
        }
    }

    fun exportModelDisplayNames(): String {
        val obj = org.json.JSONObject()
        modelDisplayNames.forEach { (k, v) -> obj.put(k, v) }
        return obj.toString()
    }

    fun registerModelDisplayName(id: String, name: String) {
        val cleanId = id.trim()
        val cleanName = name.trim()
        if (cleanId.isNotEmpty() && cleanName.isNotEmpty()) {
            modelDisplayNames[cleanId] = cleanName
        }
    }

    fun displayModelName(rawId: String): String {
        val clean = rawId.trim()
        if (clean.isEmpty()) return ""
        return modelDisplayNames[clean]?.takeIf { it.isNotBlank() } ?: prettifyModelId(clean)
    }

    fun refreshEfforts(conn: Connection? = activeConnection) {
        val agent = androidAgent ?: return
        val target = conn ?: return
        lastEffortsConnKey = effortsConnKey(target)
        viewModelScope.launch {
            try {
                val meta = agent.efforts(target)
                if (meta.displayName.isNotBlank()) {
                    registerModelDisplayName(target.model, meta.displayName)
                }
                if (meta.context > 0) contextWindow = meta.context
                if (meta.efforts.isNotEmpty()) {
                    efforts = meta.efforts
                    if (chat.effort.isNotBlank() && meta.efforts.none { it.equals(chat.effort, ignoreCase = true) }) {
                        chat.effort = meta.efforts.first()
                    }
                }
            } catch (_: Exception) {} catch (_: LinkageError) {}
        }
    }

    fun selectWorkspace(dir: File) {
        dir.mkdirs()
        workspacePath = dir.absolutePath
        val conn = activeConnection
        val label =
            if (displayPath(dir.absolutePath) == "~") "~"
            else dir.name.ifBlank { "workspace" }
        val next = Project(label, dir.absolutePath, conn)
        if (chat.turns.isEmpty()) {
            chat.project = next
        } else {
            open(Chat(next).also { it.effort = config?.effort ?: "auto" })
        }
    }

    val activeConnection: Connection?
        get() = chat.project.connection ?: savedPhone

    val connection: Connection?
        get() = activeConnection

    val engine: Engine
        get() = Engine.Phone

    val modelName: String
        get() =
            activeConnection?.model?.ifBlank { tr(isEnglish, "Выбрать модель", "Select model") }
                ?: tr(isEnglish, "Настроить модель", "Configure model")

    val modelLabel: String
        get() {
            val activeOrch = config?.activeOrchestrator?.trim().orEmpty()
            if (activeOrch.isNotEmpty()) return activeOrch
            val raw = activeConnection?.model?.trim().orEmpty()
            return if (raw.isNotEmpty()) displayModelName(raw)
            else tr(isEnglish, "Выбрать модель", "Select model")
        }

    val providerName: String
        get() = activeConnection?.provider?.ifBlank { "FlashAgent" } ?: "FlashAgent"

    var loaded = false
    var chat by mutableStateOf(Chat(defaultProject))

    val history = mutableStateListOf<Chat>()
    var panel by mutableStateOf<Panel?>(null)
    var settingsPage by mutableStateOf<String?>(null)
    var promptTier by mutableStateOf("auto")
    var searchOpen by mutableStateOf(false)
    var searchQuery by mutableStateOf("")
    val terminalEntries = mutableStateListOf<TerminalEntry>()
    val notices = mutableStateListOf<NoticeEntry>()

    fun logNotice(title: String, detail: String = "", error: Boolean = false) {
        notices.add(0, NoticeEntry(System.currentTimeMillis(), title, detail, error))
        if (notices.size > 60) notices.removeAt(notices.lastIndex)
    }
    var mode: Mode
        get() = chat.permission
        set(value) {
            chat.permission = value
        }

    var safeMode by mutableStateOf(false)
    var yoloUnlocked by mutableStateOf(false)
    var motion by mutableStateOf(true)
    var haptics by mutableStateOf(true)
    var soundEffects by mutableStateOf(true)
    var accent by mutableIntStateOf(0)
    var theme by mutableStateOf(ThemeMode.Dark)
    var hideHandle by mutableStateOf(true)
    var amoled by mutableStateOf(false)
    var compacting by mutableStateOf(false)
    private var job: Job? = null
    private var compactJob: Job? = null

    val active
        get() = chat.turns.lastOrNull()?.takeIf { it.busy }

    fun answer(turn: Turn, action: AgentAction, allow: Boolean) {
        if (turn !== active || turn.actions.lastOrNull() !== action || turn.stage != Stage.Approval)
            return
        val token = action.token ?: return
        if (turn.request?.answers?.trySend(ReviewAnswer(token, allow))?.isSuccess == true) {
            action.token = null
            turn.stage = Stage.Read
        }
    }

    fun steer() {
        val t = active ?: return
        val message = chat.draft.trim()
        if (
            t.queued != null ||
                message.isEmpty() ||
                message.length > 8000 ||
                chat.image != null ||
                chat.attachment != null ||
                t.stage == Stage.Approval
        )
            return
        if (t.request?.answers?.trySend(ReviewAnswer("", false, message))?.isSuccess == true) {
            t.queued = message
            chat.draft = ""
        }
    }

    private fun recoverPending(chat: Chat, turn: Turn) {
        turn.queued?.let {
            chat.draft = listOf(it, chat.draft).filter { it.isNotBlank() }.joinToString("\n")
            turn.queued = null
        }
    }

    fun stop() {
        val cur = active
        val now = System.currentTimeMillis()
        cur?.let {
            it.sealWork(now)
            if (it.startedAtMs > 0L) {
                it.durationMs = (now - it.startedAtMs).coerceAtLeast(1L)
            }
            recoverPending(chat, it)
            it.detach()
        }
        job?.cancel()
        cur?.stage = Stage.Stopped
        if (compacting) {
            compactJob?.cancel()
            compactJob = null
            compacting = false
            chat.compactions.lastOrNull { it.state == CompactionState.Started }?.apply {
                error = tr(isEnglish, "Сжатие отменено", "Compaction cancelled")
                state = CompactionState.Failed
            }
        }
    }

    fun flushStorage() {
        val store = storage ?: return
        viewModelScope.launch(kotlinx.coroutines.Dispatchers.IO) {
            kotlinx.coroutines.withContext(kotlinx.coroutines.NonCancellable) {
                runCatching { store.flushNow(this@Demo) }
            }
        }
    }

    fun open(next: Chat = Chat(chat.project).also { it.effort = config?.effort ?: "auto" }) {
        val prevModel = chat.project.connection?.model
        if (chat !== next) {
            stop()
            if (
                chat !in history &&
                    (chat.turns.isNotEmpty() ||
                        chat.draft.isNotBlank() ||
                        chat.attachment != null ||
                        chat.image != null)
            ) {
                history.add(0, chat)
            }
        }
        agentTurn = null
        searchOpen = false
        searchQuery = ""
        chat = next
        val nextConn = next.project.connection
        if (nextConn != null && nextConn.model != prevModel) {
            refreshEfforts(nextConn)
        }
    }

    fun deleteChat(target: Chat) {
        val t = target.totals()
        if (t.turns > 0 || t.inputTokens > 0L || t.outputTokens > 0L || t.actions > 0) {
            archivedStats = archivedStats + t
            onPersistStats?.invoke(archivedStats)
        }
        history.remove(target)
        if (chat === target) {
            stop()
            agentTurn = null
            chat = Chat(chat.project).also { it.effort = config?.effort ?: "auto" }
        }
    }

    private fun copyTurnForBranch(t: Turn): Turn {
        val copy = Turn(t.prompt, t.file, t.model, t.mode, t.image, t.document)
        copy.text = t.text
        copy.stage = if (t.busy) Stage.Stopped else t.stage
        copy.failure = t.failure
        copy.photoOnly = t.photoOnly
        copy.inputTokens = t.inputTokens
        copy.outputTokens = t.outputTokens
        copy.cachedTokens = t.cachedTokens
        copy.lastPromptTokens = t.lastPromptTokens
        copy.lastOutputTokens = t.lastOutputTokens
        copy.activeRole = t.activeRole
        copy.durationMs = t.durationMs
        copy.step = t.step
        copy.children.putAll(t.children)
        val actionMap = java.util.IdentityHashMap<AgentAction, AgentAction>()
        for (a in t.actions) {
            val dup =
                AgentAction(a.id, a.tool, a.details, a.cwd, startedAtMs = a.startedAtMs).apply {
                    caption = a.caption
                    diff = a.diff
                    output = a.output
                    failed = a.failed
                    unchanged = a.unchanged
                    declined = a.declined
                    finishedAtMs = a.finishedAtMs
                }
            actionMap[a] = dup
            copy.actions.add(dup)
        }
        if (t.feed.isNotEmpty()) {
            for (part in t.feed) {
                when (part) {
                    is Direction -> copy.feed.add(Direction(part.text))
                    is RoleTransition -> copy.feed.add(RoleTransition(part.role, part.model, part.effort))
                    is Passage -> copy.feed.add(Passage().apply { value = part.value })
                    is ReasoningBlock ->
                        copy.feed.add(
                            ReasoningBlock(part.startedAtMs).apply {
                                value = part.value
                                finishedAtMs = part.finishedAtMs
                            }
                        )
                    is AgentAction -> actionMap[part]?.let { copy.feed.add(it) }
                    is Inspections -> {
                        val grp = Inspections(part.startedAtMs).apply { finishedAtMs = part.finishedAtMs }
                        part.items.forEach { item -> actionMap[item]?.let { grp.items.add(it) } }
                        if (grp.items.isNotEmpty()) copy.feed.add(grp)
                    }
                }
            }
        } else if (t.text.isNotEmpty()) {
            copy.feed.add(Passage().apply { value = t.text })
        }
        return copy
    }

    private fun copyCompactionsForBranch(
        source: Chat,
        target: Chat,
        idMap: Map<String, String>,
    ) {
        for (comp in source.compactions) {
            if (comp.state != CompactionState.Done) continue
            val mappedId = idMap[comp.afterTurnId] ?: continue
            target.compactions.add(
                CompactionRecord(
                    afterTurnId = mappedId,
                    focus = comp.focus,
                    startedAtMs = comp.startedAtMs,
                ).apply {
                    state = CompactionState.Done
                    summary = comp.summary
                    windowBefore = comp.windowBefore
                    windowAfter = comp.windowAfter
                    inputTokens = comp.inputTokens
                    outputTokens = comp.outputTokens
                }
            )
        }
    }

    fun forkFrom(turn: Turn) {
        val idx = chat.turns.indexOf(turn)
        if (idx < 0) return
        val source = chat
        val branch =
            Chat(source.project).apply {
                permission = source.permission
                effort = source.effort
                goal = source.goal
                temperature = source.temperature
                delegate = source.delegate
                verbose = source.verbose
                val idMap = mutableMapOf<String, String>()
                for (i in 0..idx) {
                    val t = source.turns[i]
                    val copy = copyTurnForBranch(t)
                    idMap[t.id] = copy.id
                    turns.add(copy)
                }
                copyCompactionsForBranch(source, this, idMap)
            }
        open(branch)
    }

    fun editTurn(turn: Turn) {
        val idx = chat.turns.indexOf(turn)
        if (idx < 0 || active != null) return
        val source = chat
        val branch =
            Chat(source.project).apply {
                permission = source.permission
                effort = source.effort
                goal = source.goal
                temperature = source.temperature
                delegate = source.delegate
                verbose = source.verbose
                draft = turn.prompt
                image = turn.image
                attachment = turn.file
                document = turn.document
                val idMap = mutableMapOf<String, String>()
                for (i in 0 until idx) {
                    val t = source.turns[i]
                    val copy = copyTurnForBranch(t)
                    idMap[t.id] = copy.id
                    turns.add(copy)
                }
                copyCompactionsForBranch(source, this, idMap)
            }
        open(branch)
    }

    fun compactContext(focus: String = ""): Boolean {
        if (active != null || compacting) return false
        val conn = activeConnection ?: return false
        val targetChat = chat
        val lastDoneIndex = targetChat.turns.indexOfLast { !it.busy && (it.stage == Stage.Done || it.text.isNotBlank()) }
        if (lastDoneIndex < 0) return false

        val prevBoundaryId = targetChat.compactedAfterTurnId
        val startIndex =
            prevBoundaryId?.let { id ->
                val idx = targetChat.turns.indexOfFirst { it.id == id }
                if (idx >= 0) idx + 1 else 0
            } ?: 0
        val turnsToCompact =
            targetChat.turns
                .subList(startIndex.coerceAtMost(lastDoneIndex + 1), lastDoneIndex + 1)
                .filter { !it.busy }
        if (turnsToCompact.isEmpty() && targetChat.activeCompactionSummary.isBlank()) return false

        val historyPairs = turnsToCompact.map { MessagePair(it.historyPrompt, it.text, it.id) }
        val anchorTurn = targetChat.turns[lastDoneIndex]
        val priorSummary = targetChat.activeCompactionSummary
        val realUsed = contextUsedTokens
        val wsPath =
            targetChat.project.path.ifBlank {
                workspacePath.ifBlank { androidAgent?.defaultWorkspace()?.absolutePath.orEmpty() }
            }
        val effectiveMode =
            when {
                safeMode -> Mode.Plan
                sandboxInstalled -> Mode.Yolo
                else -> mode
            }

        targetChat.compactions.removeAll {
            it.afterTurnId == anchorTurn.id && it.state != CompactionState.Done
        }
        val record = CompactionRecord(afterTurnId = anchorTurn.id, focus = focus.trim())
        targetChat.compactions.add(record)
        compacting = true

        compactJob =
            viewModelScope.launch {
                try {
                    client
                        .compact(
                            conn,
                            CompactRequest(
                                session = targetChat.session,
                                workspacePath = wsPath,
                                history = historyPairs,
                                priorSummary = priorSummary,
                                focus = focus.trim(),
                                realUsed = realUsed,
                                goal = targetChat.goal,
                                promptTier = promptTier,
                                mode = effectiveMode,
                            ),
                        )
                        .collect { ev ->
                            ensureActive()
                            when (ev) {
                                is CompactEvent.Delta -> record.summary += ev.text
                                is CompactEvent.Done -> {
                                    record.summary = ev.summary
                                    record.windowBefore = ev.windowBefore
                                    record.windowAfter = ev.windowAfter
                                    record.inputTokens = ev.inputTokens
                                    record.outputTokens = ev.outputTokens
                                    record.state = CompactionState.Done
                                    logNotice(
                                        tr(isEnglish, "Сессия сжата", "Session compacted"),
                                        "${compactNumLabel(ev.windowBefore)} → ${compactNumLabel(ev.windowAfter)}",
                                    )
                                }
                            }
                        }
                    if (record.state == CompactionState.Started) {
                        record.error =
                            tr(
                                isEnglish,
                                "Сжатие не вернуло итоговую сводку",
                                "Compaction did not return a summary",
                            )
                        record.state = CompactionState.Failed
                    }
                } catch (e: CancellationException) {
                    if (record.state == CompactionState.Started) {
                        record.error = tr(isEnglish, "Сжатие отменено", "Compaction cancelled")
                        record.state = CompactionState.Failed
                    }
                } catch (e: Exception) {
                    val msg =
                        if (e is AgentProblem) e.message.orEmpty()
                        else
                            tr(
                                isEnglish,
                                "Не удалось выполнить сжатие контекста.",
                                "Failed to compact context.",
                            )
                    record.error = msg
                    record.state = CompactionState.Failed
                    logNotice(tr(isEnglish, "Ошибка сжатия", "Compaction error"), msg, error = true)
                } finally {
                    compacting = false
                }
            }
        return true
    }

    private fun compactNumLabel(n: Long): String =
        when {
            n >= 1_000_000L -> "%.1fM".format(n / 1_000_000f)
            n >= 1_000L -> "%.1fk".format(n / 1_000f)
            else -> n.toString()
        }

    fun canSend(prompt: String = chat.draft) =
        prompt.isNotBlank() || chat.image != null || chat.attachment != null

    fun send(prompt: String = chat.draft) {
        if (active != null || compacting || !canSend(prompt)) return
        if (activeConnection == null) {
            chat.draft = prompt
            panel = Panel.Providers
            return
        }
        submit(prompt, chat.attachment, chat.image, chat.document)
        chat.document = null
        chat.draft = ""
        chat.attachment = null
        chat.image = null
    }

    fun selectVariant(turn: Turn, index: Int) {
        if (active != null || compacting || turn !== chat.turns.lastOrNull()) return
        val selected = turn.variants.getOrNull(index) ?: return
        chat.turns[chat.turns.lastIndex] = selected
    }

    fun retry(turn: Turn) {
        if (active != null || compacting || turn !== chat.turns.lastOrNull()) return
        if (activeConnection == null) {
            panel = Panel.Providers
            return
        }
        submit(turn.prompt, turn.file, turn.image, turn.document, retry = true)
    }

    fun retryStoppedTurn(turn: Turn) {
        if (active != null || compacting || turn !== chat.turns.lastOrNull()) return
        if (activeConnection == null) {
            panel = Panel.Providers
            return
        }
        submit(turn.prompt, turn.file, turn.image, turn.document, retry = true)
    }

    fun continueFromStopped(turn: Turn) {
        if (
            active != null ||
                turn !== chat.turns.lastOrNull() ||
                (turn.stage != Stage.Stopped && turn.stage != Stage.Failed)
        ) return
        val doneActions =
            turn.actions.filter { it.output != null || it.declined }.takeLast(8)
        val partial = turn.text.trim()
        val continuation = buildString {
            append(if (isEnglish) CONTINUATION_PREFIX_EN else CONTINUATION_PREFIX).append(
                if (isEnglish) " Do not repeat steps already completed.\n"
                else " Не повторяй уже выполненные шаги.\n"
            )
            if (turn.prompt.isNotBlank()) {
                append(if (isEnglish) "\nOriginal request:\n" else "\nИсходный запрос:\n")
                    .append(turn.prompt.take(1500))
                    .append('\n')
            }
            if (doneActions.isNotEmpty()) {
                append(if (isEnglish) "\nAlready executed actions:\n" else "\nУже выполненные действия:\n")
                doneActions.forEach { a ->
                    val label = a.caption.ifBlank { "${a.tool}: ${a.details.take(80)}" }
                    val state =
                        when {
                            a.declined -> tr(isEnglish, "отклонено", "declined")
                            a.failed -> tr(isEnglish, "ошибка", "failed")
                            else -> tr(isEnglish, "готово", "done")
                        }
                    append("- [$state] $label\n")
                }
            }
            if (partial.isNotEmpty()) {
                append(
                    if (isEnglish) "\nPartial response already written (continue right after it):\n"
                    else "\nФрагмент уже написанного ответа (продолжи сразу после него):\n"
                )
                append(partial.takeLast(1600))
            }
        }.trim()
        submit(continuation, null, null, null, retry = false)
    }

    private fun submit(
        prompt: String,
        file: String?,
        image: String?,
        document: String?,
        retry: Boolean = false,
    ) {
        val conn = activeConnection ?: return
        val wsPath =
            chat.project.path.ifBlank {
                workspacePath.ifBlank { androidAgent?.defaultWorkspace()?.absolutePath.orEmpty() }
            }
        val effectiveMode =
            when {
                safeMode -> Mode.Plan
                sandboxInstalled -> Mode.Yolo
                else -> mode
            }
        val turn = Turn(prompt.trim(), file, conn.model, effectiveMode, image, document).apply {
            startedAtMs = System.currentTimeMillis()
        }
        history.remove(chat)
        history.add(0, chat)
        if (retry) {
            val old = chat.turns.last()
            val variants = old.variants.ifEmpty { listOf(old) } + turn
            variants.forEach { it.variants = variants }
            chat.turns[chat.turns.lastIndex] = turn
        } else {
            chat.turns.add(turn)
        }

        val compStart =
            chat.compactedAfterTurnId?.let { id ->
                val idx = chat.turns.indexOfFirst { it.id == id }
                if (idx >= 0) idx + 1 else 0
            } ?: 0
        val contextEnd = (chat.turns.size - 1).coerceAtLeast(compStart)
        val context =
            chat.turns
                .subList(compStart.coerceAtMost(contextEnd), contextEnd)
                .filter { it.stage == Stage.Done }
                .takeLast(12)
                .map { MessagePair(it.historyPrompt, it.text, it.id) }
        val request =
            AgentRequest(
                session = chat.session,
                prompt = turn.prompt,
                history = context,
                file = file,
                document = document,
                image = image,
                mode = turn.mode,
                turn = turn.id,
                effort = chat.effort,
                promptTier = promptTier,
                workspacePath = wsPath,
                safe = safeMode,
                goal = chat.goal,
                temperature = chat.temperature,
                delegate = chat.delegate,
                summary = chat.activeCompactionSummary,
            )
        val owner = chat
        turn.request = request
        job =
            viewModelScope.launch {
                try {
                    client.stream(conn, request).collect { event ->
                        ensureActive()
                        turn.receive(event)
                    }
                    ensureActive()
                    turn.stage = Stage.Done
                    val autoCompact = config?.autoCompactContext ?: true
                    val compactThreshold =
                        (config?.contextCompactThreshold ?: 0).let { if (it in 50..95) it else 85 }
                    if (
                        autoCompact &&
                            contextWindow > 0 &&
                            contextFill >= compactThreshold / 100f &&
                            owner.turns.count { it.stage == Stage.Done } >= 2
                    ) {
                        compactContext("")
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    ensureActive()
                    turn.failure =
                        when {
                            e is AgentProblem -> e.message
                            e is SecurityException || e is java.io.FileNotFoundException ->
                                tr(isEnglish, "Прикрепи файл заново.", "Please reattach the file.")
                            else ->
                                tr(
                                    isEnglish,
                                    "Не удалось выполнить запрос. Проверь подключение и настройки провайдера.",
                                    "Request failed. Check your connection and provider settings.",
                                )
                        }
                    logNotice(
                        tr(isEnglish, "Ошибка запроса", "Request error"),
                        turn.failure.orEmpty(),
                        error = true,
                    )
                    turn.stage = Stage.Failed
                } finally {
                    val finishedNow = System.currentTimeMillis()
                    turn.sealWork(finishedNow)
                    if (turn.startedAtMs > 0L) {
                        turn.durationMs = (finishedNow - turn.startedAtMs).coerceAtLeast(1L)
                    }
                    recoverPending(owner, turn)
                    turn.detach()
                }
            }
    }
}

class AgentAction(
    val id: Long,
    val tool: String,
    val details: String,
    val cwd: String,
    val startedAtMs: Long = System.currentTimeMillis(),
) : FeedPart {
    var caption = ""
    var token by mutableStateOf<String?>(null)
    var diff by mutableStateOf("")
    var output by mutableStateOf<String?>(null)
    var failed by mutableStateOf(false)
    var unchanged by mutableStateOf(false)
    var declined by mutableStateOf(false)
    var finishedAtMs by mutableLongStateOf(0L)
}

/**
 * Exact Kotlin port of `flashagent_tui::prettify_model_id` (`crates/tui/src/text.rs`):
 * `deepseek-v4.1-flash` -> `"DeepSeek V4.1 Flash"`,
 * `qwen3.6-35b-a3b-mtp@iq3_xxs` -> `"Qwen3.6 35B A3B MTP @ IQ3_XXS"`.
 * Server-supplied `display_name` always takes priority over this fallback.
 */
internal fun prettifyModelId(raw: String): String {
    val brands =
        listOf(
            "deepseek" to "DeepSeek",
            "chatglm" to "ChatGLM",
            "opencode" to "OpenCode",
            "openai" to "OpenAI",
        )
    val acronyms = setOf("gpt", "glm", "mtp", "moe", "vl", "it", "ocr", "tts", "vlm", "api")
    val trimmed = raw.trim()
    if (trimmed.isEmpty()) return ""
    val atIdx = trimmed.indexOf('@')
    val base = if (atIdx >= 0) trimmed.substring(0, atIdx) else trimmed
    val quant = if (atIdx >= 0) trimmed.substring(atIdx + 1) else null

    val out = ArrayList<String>()
    for (token in base.split('-', '_')) {
        if (token.isEmpty()) continue
        if (
            token.length > 1 &&
                token[0] == 'v' &&
                token.substring(1).all { it.isDigit() || it == '.' }
        ) {
            out.add("V" + token.substring(1))
            continue
        }
        val brand = brands.firstOrNull { (low, _) -> token.equals(low, ignoreCase = true) }?.second
        if (brand != null) {
            out.add(brand)
            continue
        }
        val looksLikeOSeries =
            (token.length > 1 &&
                (token[0] == 'o' || token[0] == 'O') &&
                token.substring(1).all { it.isDigit() }) ||
                (token.length > 1 &&
                    (token.last() == 'o' || token.last() == 'O') &&
                    token.dropLast(1).all { it.isDigit() })
        if (looksLikeOSeries) {
            out.add(token)
            continue
        }
        val lettersEnd = token.indexOfFirst { !it.isDigit() }.let { if (it < 0) token.length else it }
        val digits = token.substring(0, lettersEnd)
        val tail = token.substring(lettersEnd)
        if (digits.isNotEmpty() && tail.isNotEmpty() && tail.all { it in 'a'..'z' || it in 'A'..'Z' }) {
            out.add(digits + tail.uppercase())
            continue
        }
        if (token.lowercase() in acronyms) {
            out.add(token.uppercase())
            continue
        }
        if (
            token.length <= 4 &&
                (token[0] in 'a'..'z' || token[0] in 'A'..'Z') &&
                token.any { it.isDigit() }
        ) {
            out.add(token.uppercase())
            continue
        }
        val first = token[0]
        if (first.isDigit()) {
            out.add(token)
        } else {
            out.add(first.uppercaseChar() + token.substring(1))
        }
    }
    val sb = StringBuilder(out.joinToString(" "))
    if (quant != null) {
        if (sb.isNotEmpty()) sb.append(" @ ")
        sb.append(quant.uppercase())
    }
    return sb.toString()
}
