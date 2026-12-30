package dev.flashagent.mobile

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.system.Os
import android.system.OsConstants
import android.util.Base64
import androidx.annotation.Keep
import java.io.ByteArrayOutputStream
import java.io.DataOutputStream
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.firstOrNull
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

@Keep
internal object NativeAgent {
    init {
        System.loadLibrary("flashagent_mobile")
    }

    external fun start(fd: Int)
}

enum class Engine(val title: String) {
    Phone("FlashAgent"),
}

data class BackendPresetInfo(
    val name: String,
    val protocol: String,
    val url: String,
    val description: String,
    val local: Boolean,
    val userAgent: String = "",
)

data class DiscoveredModelInfo(
    val id: String,
    val context: Int,
    val efforts: List<String> = emptyList(),
    val tools: Boolean = false,
    val vision: Boolean = false,
    val thinking: Boolean = false,
    val loaded: Boolean = false,
    val displayName: String = "",
)

data class ModelMetaInfo(
    val efforts: List<String>,
    val context: Int,
    val displayName: String = "",
)

data class OrchestratorPresetInfo(
    val name: String,
    val plannerProvider: String,
    val plannerModel: String,
    val executorProvider: String,
    val executorModel: String,
)

data class DiscoveryResult(
    val models: List<DiscoveredModelInfo>,
    val active: String,
    val reachableWithoutListing: Boolean,
)

data class SavedProvider(
    val name: String,
    val protocol: String,
    val url: String,
    val model: String,
    val hasKey: Boolean,
    val userAgent: String,
    val active: Boolean,
)

data class AppConfigState(
    val setupCompleted: Boolean,
    val activeProvider: String,
    val activeModel: String,
    val activeUrl: String,
    val activeProtocol: String,
    val effort: String,
    val safeMode: Boolean,
    val yoloEnabled: Boolean,
    val temperature: Float,
    val providers: List<SavedProvider>,
    val crashReports: Boolean = true,
    val autoSaveSessions: Boolean = true,
    val interfaceLanguage: String = "auto",
    val autoCheckUpdates: Boolean = true,
    val updateChannel: String = "Beta",
    val showMascot: Boolean = true,
    val showTips: Boolean = true,
    val showTtft: Boolean = true,
    val showTokens: Boolean = true,
    val showToasts: Boolean = true,
    val animations: Boolean = true,
    val contextWarnThreshold: Int = 80,
    val autoCompactContext: Boolean = true,
    val contextCompactThreshold: Int = 0,
    val autoWarmPromptCache: Boolean = false,
    val webTools: Boolean = true,
    val networkRetries: Int = 2,
    val samplingPreset: String = "Coding",
    val goalMaxSteps: Int = 0,
    val goalMaxMinutes: Int = 0,
    val goalMaxOutputTokens: Long = 0,
    val disabledTools: List<String> = emptyList(),
    val baseStyle: String = "Default",
    val traitWarm: String = "Default",
    val traitEnthusiastic: String = "Default",
    val traitHeadersLists: String = "Default",
    val traitEmoji: String = "Default",
    val progressRecaps: Boolean = false,
    val activeOrchestrator: String = "",
    val escalationErrorThreshold: Int = 2,
    val fallbackToPlanner: Boolean = false,
    val goalMaxPlannerHandoffs: Int = 0,
    val orchestratorPresets: List<OrchestratorPresetInfo> = emptyList(),
    val subagentRoles: List<String> = listOf("researcher", "reviewer", "planner"),
)

class Connection(
    val engine: Engine = Engine.Phone,
    val model: String,
    val provider: String,
    val url: String = "",
    val key: String = "",
    val protocol: String = "openai",
    val userAgent: String = "",
)

data class MessagePair(val prompt: String, val answer: String, val turn: String = "")

data class AgentRequest(
    val session: String,
    val prompt: String,
    val history: List<MessagePair>,
    val file: String?,
    val document: String?,
    val image: String?,
    val mode: Mode = Mode.Manual,
    val turn: String = "",
    val effort: String = "",
    val promptTier: String = "auto",
    val workspacePath: String = "",
    val safe: Boolean = false,
    val goal: String = "",
    val temperature: Float? = null,
    val delegate: Boolean = false,
    val summary: String = "",
) {
    val answers = Channel<ReviewAnswer>(16)
}

data class CompactRequest(
    val session: String,
    val workspacePath: String,
    val history: List<MessagePair>,
    val priorSummary: String,
    val focus: String,
    val realUsed: Long,
    val goal: String,
    val promptTier: String,
    val mode: Mode,
)

sealed interface CompactEvent {
    data class Delta(val text: String) : CompactEvent

    data class Done(
        val summary: String,
        val windowBefore: Long,
        val windowAfter: Long,
        val saved: Long,
        val inputTokens: Long,
        val outputTokens: Long,
    ) : CompactEvent
}

class ReviewAnswer(
    val token: String,
    val allow: Boolean,
    val steer: String? = null,
    val child: String? = null,
)

sealed interface AgentEvent {
    data class Child(
        val id: String,
        val role: String,
        val task: String,
        val state: String,
        val answer: String = "",
    ) : AgentEvent

    class Usage(val input: Long, val output: Long, val cached: Long, val role: String = "") : AgentEvent

    class Caption(val title: String, val call: String, val fold: Boolean) : AgentEvent

    class Steered(val value: String) : AgentEvent

    data class RoleSwitch(
        val role: String,
        val provider: String,
        val model: String,
        val effort: String,
    ) : AgentEvent

    class Step(val number: Int) : AgentEvent

    class Phase(val phase: String, val tool: String) : AgentEvent

    class Reasoning(val delta: String) : AgentEvent

    class Text(val delta: String) : AgentEvent

    class Start(
        val id: Long,
        val tool: String,
        val details: String,
        val cwd: String,
        val call: String = "",
        val header: String = "",
    ) : AgentEvent

    class Review(val id: Long, val token: String?, val diff: String) : AgentEvent

    class Denied(val id: Long) : AgentEvent

    class End(
        val id: Long,
        val failed: Boolean,
        val output: String,
        val unchanged: Boolean = false,
    ) : AgentEvent
}

interface AgentClient {
    fun stream(connection: Connection, request: AgentRequest): Flow<AgentEvent>

    fun compact(connection: Connection, request: CompactRequest): Flow<CompactEvent> = emptyFlow()
}

class AgentProblem(message: String) : IOException(message)

class AndroidAgent(private val context: Context) : AgentClient {
    val sandbox = LinuxSandbox(context)
    val homeDir: File = context.filesDir
    @Volatile var useEnglish: Boolean = resolveEnglish("auto")

    fun defaultWorkspace(): File =
        File(context.filesDir, "workspaces/default").apply { mkdirs() }

    suspend fun catalog(): Pair<List<String>, List<String>> {
        val resp = call { JSONObject().put("op", "catalog") }
        if (resp.has("error")) throw AgentProblem(errorMessage(resp))
        val info = resp.getJSONObject("info")
        val cmds = info.getJSONArray("commands")
        val effs = info.getJSONArray("efforts")
        return List(cmds.length()) { cmds.getString(it) } to
            List(effs.length()) { effs.getString(it) }
    }

    suspend fun checkApk(channel: String): JSONObject {
        val resp = call { JSONObject().put("op", "check_apk").put("update_channel", channel) }
        if (resp.has("error")) throw AgentProblem(tr(useEnglish, "Не удалось получить список выпусков.", "Could not retrieve releases."))
        return resp.getJSONObject("info")
    }

    suspend fun presets(): List<BackendPresetInfo> {
        val resp = call { JSONObject().put("op", "presets") }
        if (resp.has("error")) throw AgentProblem(errorMessage(resp))
        val arr = resp.getJSONObject("info").getJSONArray("presets")
        return List(arr.length()) { i ->
            val o = arr.getJSONObject(i)
            BackendPresetInfo(
                name = o.getString("name"),
                protocol = o.getString("protocol"),
                url = o.getString("url"),
                description = o.getString("description"),
                local = o.getBoolean("local"),
                userAgent = o.optString("userAgent", ""),
            )
        }
    }

    suspend fun discover(
        protocol: String,
        url: String,
        key: String,
        userAgent: String = "",
        provider: String = "",
    ): DiscoveryResult {
        val resp = call {
            JSONObject()
                .put("op", "discover")
                .put("home", homeDir.absolutePath)
                .put("provider", provider)
                .put("protocol", protocol)
                .put("url", url)
                .put("key", key)
                .put("user_agent", userAgent)
        }
        if (resp.has("error")) throw AgentProblem(errorMessage(resp))
        val info = resp.getJSONObject("info")
        val arr = info.getJSONArray("models")
        val models =
            List(arr.length()) { i ->
                val m = arr.getJSONObject(i)
                val effArr = m.optJSONArray("efforts")
                val effList =
                    if (effArr != null) List(effArr.length()) { effArr.getString(it) }
                    else emptyList()
                DiscoveredModelInfo(
                    id = m.getString("id"),
                    context = m.optInt("context", 0),
                    efforts = effList,
                    tools = m.optBoolean("tools", false),
                    vision = m.optBoolean("vision", false),
                    thinking = m.optBoolean("thinking", false),
                    loaded = m.optBoolean("loaded", false),
                    displayName = m.optString("displayName", ""),
                )
            }
        return DiscoveryResult(
            models = models,
            active = info.optString("active", ""),
            reachableWithoutListing = info.optBoolean("reachableWithoutListing", false),
        )
    }

    suspend fun efforts(connection: Connection): ModelMetaInfo {
        val resp = call {
            JSONObject()
                .put("op", "efforts")
                .put("home", homeDir.absolutePath)
                .put("protocol", connection.protocol)
                .put("url", connection.url)
                .put("model", connection.model)
                .put("key", connection.key)
                .put("user_agent", connection.userAgent)
        }
        val info = resp.optJSONObject("info") ?: return ModelMetaInfo(emptyList(), 0)
        val arr = info.optJSONArray("efforts")
        val list = if (arr != null) List(arr.length()) { arr.getString(it) } else emptyList()
        return ModelMetaInfo(
            efforts = list,
            context = info.optInt("context", 0),
            displayName = info.optString("displayName", ""),
        )
    }

    suspend fun configGet(): AppConfigState {
        val resp = call {
            JSONObject().put("op", "config_get").put("home", homeDir.absolutePath)
        }
        if (resp.has("error")) throw AgentProblem(errorMessage(resp))
        return parseConfig(resp.getJSONObject("info"))
    }

    suspend fun configSaveProvider(
        name: String,
        protocol: String,
        url: String,
        model: String,
        key: String,
        userAgent: String = "",
    ): AppConfigState {
        val resp = call {
            JSONObject()
                .put("op", "config_save_provider")
                .put("home", homeDir.absolutePath)
                .put("provider", name)
                .put("protocol", protocol)
                .put("url", url)
                .put("model", model)
                .put("key", key)
                .put("user_agent", userAgent)
        }
        if (resp.has("error")) throw AgentProblem(errorMessage(resp))
        return parseConfig(resp.getJSONObject("info"))
    }

    suspend fun configDeleteProvider(name: String): AppConfigState {
        val resp = call {
            JSONObject()
                .put("op", "config_delete_provider")
                .put("home", homeDir.absolutePath)
                .put("provider", name)
        }
        if (resp.has("error")) throw AgentProblem(errorMessage(resp))
        return parseConfig(resp.getJSONObject("info"))
    }

    suspend fun configPatch(patch: JSONObject): AppConfigState {
        val resp = call {
            JSONObject()
                .put("op", "config_patch")
                .put("home", homeDir.absolutePath)
                .put("patch", patch)
        }
        if (resp.has("error")) throw AgentProblem(errorMessage(resp))
        return parseConfig(resp.getJSONObject("info"))
    }

    suspend fun runToolTest(): Pair<Boolean, String> {
        val resp = call {
            JSONObject().put("op", "tool_test").put("home", homeDir.absolutePath)
        }
        val info =
            resp.optJSONObject("info")
                ?: return false to
                    tr(useEnglish, "Нет ответа от ядра.", "No response from core.")
        return info.optBoolean("ok", false) to info.optString("summary", "")
    }

    suspend fun memoryGet(): String {
        val resp = call {
            JSONObject().put("op", "memory_get").put("home", homeDir.absolutePath)
        }
        return resp.optJSONObject("info")?.optString("text", "") ?: ""
    }

    suspend fun memorySave(text: String) {
        val resp = call {
            JSONObject()
                .put("op", "memory_save")
                .put("home", homeDir.absolutePath)
                .put("prompt", text)
        }
        if (resp.has("error")) throw AgentProblem(errorMessage(resp))
    }

    suspend fun rules(workspacePath: String): String {
        val ws = resolveWorkspace(workspacePath)
        val resp = call {
            JSONObject().put("op", "rules").put("workspace", ws.absolutePath)
        }
        return resp.optJSONObject("info")?.optString("text", "") ?: ""
    }

    suspend fun configSetActive(
        provider: String? = null,
        model: String? = null,
        effort: String? = null,
        safeMode: Boolean = false,
        yoloEnabled: Boolean? = null,
        temperature: Float? = null,
    ): AppConfigState {
        val resp = call {
            JSONObject().apply {
                put("op", "config_set_active")
                put("home", homeDir.absolutePath)
                if (!provider.isNullOrBlank()) put("provider", provider)
                if (!model.isNullOrBlank()) put("model", model)
                if (!effort.isNullOrBlank()) put("effort", effort)
                put("safe", safeMode)
                if (yoloEnabled != null) put("yolo", yoloEnabled)
                if (temperature != null) put("temperature", temperature.toDouble())
            }
        }
        if (resp.has("error")) throw AgentProblem(errorMessage(resp))
        return parseConfig(resp.getJSONObject("info"))
    }

    suspend fun tools(workspacePath: String, mode: Mode, safe: Boolean, delegate: Boolean): List<String> {
        val ws = resolveWorkspace(workspacePath)
        val resp = call {
            JSONObject()
                .put("op", "tools")
                .put("home", homeDir.absolutePath)
                .put("workspace", ws.absolutePath)
                .put("mode", mode.name)
                .put("safe", safe)
                .put("delegate", delegate)
        }
        if (resp.has("error")) return emptyList()
        val arr = resp.getJSONObject("info").getJSONArray("tools")
        return List(arr.length()) { arr.getString(it) }
    }

    suspend fun diff(workspacePath: String): String {
        val ws = resolveWorkspace(workspacePath)
        val resp = call {
            JSONObject()
                .put("op", "diff")
                .put("workspace", ws.absolutePath)
                .put("sandbox", sandbox.envJson())
        }
        return resp.optJSONObject("info")?.optString("text", "") ?: ""
    }

    suspend fun mcpProbe(workspacePath: String, serverName: String): Triple<Boolean, String, List<String>> {
        val ws = resolveWorkspace(workspacePath)
        val resp = call {
            JSONObject()
                .put("op", "mcp_probe")
                .put("home", homeDir.absolutePath)
                .put("workspace", ws.absolutePath)
                .put("sandbox", sandbox.envJson())
                .put("prompt", serverName)
        }
        val info =
            resp.optJSONObject("info")
                ?: return Triple(
                    false,
                    tr(useEnglish, "Нет ответа от MCP-моста", "No response from MCP bridge"),
                    emptyList(),
                )
        val ok = info.optBoolean("ok", false)
        if (!ok) {
            return Triple(
                false,
                info.optString(
                    "error",
                    tr(useEnglish, "Не удалось подключиться", "Failed to connect"),
                ),
                emptyList(),
            )
        }
        val arr = info.optJSONArray("tools")
        val tools = if (arr != null) List(arr.length()) { arr.optString(it) } else emptyList()
        val ms = info.optLong("latencyMs", 0L)
        return Triple(
            true,
            tr(
                useEnglish,
                "Подключено · ${tools.size} инстр. · ${ms} мс",
                "Connected · ${tools.size} tools · ${ms} ms",
            ),
            tools,
        )
    }

    override fun stream(connection: Connection, request: AgentRequest): Flow<AgentEvent> = flow {
        var complete = false
        val ws = resolveWorkspace(request.workspacePath)
        exchange(request.answers) {
            val old = JSONArray()
            request.history.forEach {
                old.put(
                    JSONObject()
                        .put("turn", it.turn)
                        .put("prompt", it.prompt)
                        .put("answer", it.answer)
                )
            }
            val json =
                JSONObject()
                    .put("op", "chat")
                    .put("home", homeDir.absolutePath)
                    .put("workspace", ws.absolutePath)
                    .put("sandbox", sandbox.envJson())
                    .put("adb_bridge", LocalAdbManager.isConnectedNow() || LocalAdbManager.hasSavedPairing(context))
                    .put("provider", connection.provider)
                    .put("protocol", connection.protocol)
                    .put("url", connection.url)
                    .put("key", connection.key)
                    .put("user_agent", connection.userAgent)
                    .put("model", connection.model)
                    .put("session", request.session)
                    .put("turn", request.turn)
                    .put("mode", request.mode.name)
                    .put("safe", request.safe)
                    .put("effort", request.effort)
                    .put("prompt_tier", request.promptTier)
                    .put("goal", request.goal)
                    .put("delegate", request.delegate)
                    .put("history", old)
                    .put("prompt", request.prompt)
                    .put("summary", request.summary)
                    .put("file", request.file)
            request.temperature?.let { json.put("temperature", it.toDouble()) }
            request.document?.let { json.put("document", readText(it)) }
            request.image?.let { json.put("image", photo(it)) }
            json
        }.collect { event ->
            when {
                event.has("delta") -> emit(AgentEvent.Text(event.getString("delta")))
                event.has("thinking") -> emit(AgentEvent.Reasoning(event.getString("thinking")))
                event.has("step") -> emit(AgentEvent.Step(event.optInt("step")))
                event.has("usage") -> {
                    val u = event.getJSONObject("usage")
                    emit(
                        AgentEvent.Usage(
                            if (u.has("prompt")) u.optLong("prompt") else u.optLong("input"),
                            if (u.has("completion")) u.optLong("completion") else u.optLong("output"),
                            if (u.has("cacheRead")) u.optLong("cacheRead") else u.optLong("cached"),
                            u.optString("role", ""),
                        )
                    )
                }
                event.has("steered") -> emit(AgentEvent.Steered(event.getString("steered")))
                event.has("role_switch") -> {
                    val rs = event.getJSONObject("role_switch")
                    emit(
                        AgentEvent.RoleSwitch(
                            role = rs.optString("role", "planner"),
                            provider = rs.optString("provider", ""),
                            model = rs.optString("model", ""),
                            effort = rs.optString("effort", ""),
                        )
                    )
                }
                event.has("agent") -> {
                    val a = event.getJSONObject("agent")
                    emit(
                        AgentEvent.Child(
                            id = a.optString("id"),
                            role = a.optString("role"),
                            task = a.optString("task"),
                            state = a.optString("state"),
                            answer = a.optString("answer"),
                        )
                    )
                }
                event.has("tool") -> {
                    emit(
                        AgentEvent.Start(
                            id = event.getLong("id"),
                            tool = event.getString("tool"),
                            details = event.optString("details"),
                            cwd = event.optString("cwd"),
                            call = event.optString("call"),
                            header = event.optString("header"),
                        )
                    )
                }
                event.has("approval") -> {
                    emit(
                        AgentEvent.Review(
                            id = event.getLong("id"),
                            token =
                                if (!event.isNull("approval"))
                                    event.optString("approval", "").ifBlank { null }
                                else null,
                            diff =
                                if (!event.isNull("diff")) event.optString("diff", "") else "",
                        )
                    )
                }
                event.has("preview") -> {
                    emit(
                        AgentEvent.Review(
                            id = event.getLong("id"),
                            token = null,
                            diff =
                                if (!event.isNull("preview")) event.optString("preview", "")
                                else "",
                        )
                    )
                }
                event.has("declined") -> emit(AgentEvent.Denied(event.getLong("declined")))
                event.has("finished") -> {
                    emit(
                        AgentEvent.End(
                            id = event.getLong("finished"),
                            failed = event.optBoolean("error"),
                            output = event.optString("output"),
                            unchanged = event.optBoolean("unchanged"),
                        )
                    )
                }
                event.optBoolean("done") -> complete = true
                event.opt("error") is String -> throw AgentProblem(errorMessage(event))
            }
        }
        if (!complete) {
            throw AgentProblem(
                tr(
                    useEnglish,
                    "Соединение прервалось. Повтори запрос.",
                    "Connection interrupted. Please retry.",
                )
            )
        }
    }

    override fun compact(connection: Connection, request: CompactRequest): Flow<CompactEvent> = flow {
        var done = false
        val ws = resolveWorkspace(request.workspacePath)
        exchange(null) {
            val old = JSONArray()
            request.history.forEach {
                old.put(
                    JSONObject()
                        .put("turn", it.turn)
                        .put("prompt", it.prompt)
                        .put("answer", it.answer)
                )
            }
            JSONObject()
                .put("op", "compact")
                .put("home", homeDir.absolutePath)
                .put("workspace", ws.absolutePath)
                .put("sandbox", sandbox.envJson())
                .put("provider", connection.provider)
                .put("protocol", connection.protocol)
                .put("url", connection.url)
                .put("key", connection.key)
                .put("user_agent", connection.userAgent)
                .put("model", connection.model)
                .put("session", request.session)
                .put("mode", request.mode.name)
                .put("prompt_tier", request.promptTier)
                .put("goal", request.goal)
                .put("summary", request.priorSummary)
                .put("real_used", request.realUsed)
                .put("history", old)
                .put("prompt", request.focus)
        }.collect { event ->
            when {
                event.has("delta") -> emit(CompactEvent.Delta(event.getString("delta")))
                event.has("compacted") -> {
                    val c = event.getJSONObject("compacted")
                    done = true
                    emit(
                        CompactEvent.Done(
                            summary = c.getString("summary"),
                            windowBefore = c.optLong("windowBefore"),
                            windowAfter = c.optLong("windowAfter"),
                            saved = c.optLong("saved"),
                            inputTokens = c.optLong("inputTokens"),
                            outputTokens = c.optLong("outputTokens"),
                        )
                    )
                }
                event.opt("error") is String -> throw AgentProblem(errorMessage(event))
            }
        }
        if (!done) {
            throw AgentProblem(
                tr(
                    useEnglish,
                    "Сжатие прервалось до завершения.",
                    "Compaction interrupted before completion.",
                )
            )
        }
    }

    private fun resolveWorkspace(path: String): File {
        val dir = if (path.isNotBlank()) File(path) else defaultWorkspace()
        if (!dir.exists()) dir.mkdirs()
        return if (dir.isDirectory) dir else defaultWorkspace()
    }

    private fun parseConfig(info: JSONObject): AppConfigState {
        val arr = info.optJSONArray("providers") ?: JSONArray()
        val providers =
            List(arr.length()) { i ->
                val p = arr.getJSONObject(i)
                SavedProvider(
                    name = p.getString("name"),
                    protocol = p.optString("protocol", "openai"),
                    url = p.optString("url", ""),
                    model = p.optString("model", ""),
                    hasKey = p.optBoolean("hasKey", false),
                    userAgent = p.optString("userAgent", ""),
                    active = p.optBoolean("active", false),
                )
            }
        val disabledArr = info.optJSONArray("disabledTools") ?: JSONArray()
        val disabledTools = List(disabledArr.length()) { disabledArr.getString(it) }
        val orchArr = info.optJSONArray("orchestratorPresets") ?: JSONArray()
        val orchPresets =
            List(orchArr.length()) { i ->
                val o = orchArr.getJSONObject(i)
                OrchestratorPresetInfo(
                    name = o.optString("name"),
                    plannerProvider = o.optString("plannerProvider"),
                    plannerModel = o.optString("plannerModel"),
                    executorProvider = o.optString("executorProvider"),
                    executorModel = o.optString("executorModel"),
                )
            }
        val subArr = info.optJSONArray("subagentRoles") ?: JSONArray()
        val subRoles = List(subArr.length()) { subArr.getString(it) }
        return AppConfigState(
            setupCompleted = info.optBoolean("setupCompleted", false),
            activeProvider = info.optString("activeProvider", ""),
            activeModel = info.optString("activeModel", ""),
            activeUrl = info.optString("activeUrl", ""),
            activeProtocol = info.optString("activeProtocol", "openai"),
            effort = info.optString("effort", "auto"),
            safeMode = info.optBoolean("safeMode", false),
            yoloEnabled = info.optBoolean("yoloEnabled", false),
            temperature = info.optDouble("temperature", 0.6).toFloat(),
            providers = providers,
            crashReports = info.optBoolean("crashReports", true),
            autoSaveSessions = info.optBoolean("autoSaveSessions", true),
            interfaceLanguage = info.optString("interfaceLanguage", "auto").ifBlank { "auto" },
            autoCheckUpdates = info.optBoolean("autoCheckUpdates", true),
            updateChannel = info.optString("updateChannel", "Beta"),
            showMascot = info.optBoolean("showMascot", true),
            showTips = info.optBoolean("showTips", true),
            showTtft = info.optBoolean("showTtft", true),
            showTokens = info.optBoolean("showTokens", true),
            showToasts = info.optBoolean("showToasts", true),
            animations = info.optBoolean("animations", true),
            contextWarnThreshold = info.optInt("contextWarnThreshold", 80),
            autoCompactContext = info.optBoolean("autoCompactContext", true),
            contextCompactThreshold = info.optInt("contextCompactThreshold", 0),
            autoWarmPromptCache = info.optBoolean("autoWarmPromptCache", false),
            webTools = info.optBoolean("webTools", true),
            networkRetries = info.optInt("networkRetries", 2),
            samplingPreset = info.optString("samplingPreset", "Coding"),
            goalMaxSteps = info.optInt("goalMaxSteps", 0),
            goalMaxMinutes = info.optInt("goalMaxMinutes", 0),
            goalMaxOutputTokens = info.optLong("goalMaxOutputTokens", 0L),
            disabledTools = disabledTools,
            baseStyle = info.optString("baseStyle", "Default"),
            traitWarm = info.optString("traitWarm", "Default"),
            traitEnthusiastic = info.optString("traitEnthusiastic", "Default"),
            traitHeadersLists = info.optString("traitHeadersLists", "Default"),
            traitEmoji = info.optString("traitEmoji", "Default"),
            progressRecaps = info.optBoolean("progressRecaps", false),
            activeOrchestrator = info.optString("activeOrchestrator", ""),
            escalationErrorThreshold = info.optInt("escalationErrorThreshold", 2),
            fallbackToPlanner = info.optBoolean("fallbackToPlanner", false),
            goalMaxPlannerHandoffs = info.optInt("goalMaxPlannerHandoffs", 0),
            orchestratorPresets = orchPresets,
            subagentRoles = subRoles,
        )
    }

    private fun errorMessage(event: JSONObject): String {
        val en = useEnglish
        return when (event.optString("error")) {
            "http" ->
                when (val status = event.optInt("status")) {
                    401, 403 ->
                        tr(
                            en,
                            "Провайдер отклонил ключ (HTTP $status). Проверь API-ключ.",
                            "Provider rejected the API key (HTTP $status). Check your API key.",
                        )
                    404 ->
                        tr(
                            en,
                            "Модель или endpoint не найдены (HTTP 404).",
                            "Model or endpoint not found (HTTP 404).",
                        )
                    429 ->
                        tr(
                            en,
                            "Лимит запросов (HTTP 429). Повтори чуть позже.",
                            "Rate limit exceeded (HTTP 429). Please retry later.",
                        )
                    else ->
                        tr(
                            en,
                            "Провайдер вернул HTTP $status.",
                            "Provider returned HTTP $status.",
                        )
                }
            "file" ->
                tr(
                    en,
                    "Файл недоступен. Выбери его заново.",
                    "File unavailable. Please select it again.",
                )
            "size" ->
                tr(en, "Файл превышает 256 КБ.", "File exceeds 256 KB limit.")
            "timeout" ->
                tr(en, "Модель не ответила за 5 минут.", "Model timed out after 5 minutes.")
            "settings" ->
                tr(
                    en,
                    "Проверь адрес API, протокол и название модели.",
                    "Check API URL, protocol, and model name.",
                )
            "provider" ->
                tr(
                    en,
                    "Нет ответа от сервера. Проверь сеть, адрес API и запущен ли сервер.",
                    "No response from server. Check network, API URL, and that the server is running.",
                )
            "incomplete" ->
                tr(en, "Модель не завершила ответ.", "Model did not finish its response.")
            "last_provider" ->
                tr(
                    en,
                    "Нельзя удалить последний профиль провайдера.",
                    "Cannot delete the last provider profile.",
                )
            else -> tr(en, "Не удалось обработать запрос.", "Failed to process request.")
        }
    }

    private fun readText(uri: String): String {
        val en = useEnglish
        val parsed = Uri.parse(uri)
        val inputStream =
            if (parsed.scheme.isNullOrEmpty()) {
                File(uri).takeIf { it.isFile }?.inputStream()
            } else {
                context.contentResolver.openInputStream(parsed)
            }
        val bytes =
            inputStream?.use { input ->
                val data = ByteArray(256 * 1024 + 1)
                var n = 0
                while (n < data.size) {
                    val count = input.read(data, n, data.size - n)
                    if (count < 0) break
                    n += count
                }
                if (n == data.size) {
                    throw AgentProblem(
                        tr(en, "Прикрепи файл до 256 КБ.", "Attach a file up to 256 KB.")
                    )
                }
                data.copyOf(n)
            } ?: throw AgentProblem(
                tr(en, "Не удалось открыть файл.", "Could not open file.")
            )
        if (0.toByte() in bytes) {
            throw AgentProblem(
                tr(en, "Нужен текстовый файл UTF-8.", "A UTF-8 text file is required.")
            )
        }
        return bytes.decodeToString(throwOnInvalidSequence = true)
    }

    private fun photo(uri: String): String {
        val en = useEnglish
        val parsed = Uri.parse(uri)
        val src =
            if (parsed.scheme.isNullOrEmpty()) {
                ImageDecoder.createSource(File(uri))
            } else {
                ImageDecoder.createSource(context.contentResolver, parsed)
            }
        val image =
            ImageDecoder.decodeBitmap(src) { decoder, info, _ ->
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                val factor = maxOf(info.size.width, info.size.height) / 1600f
                if (factor > 1) {
                    decoder.setTargetSize(
                        (info.size.width / factor).toInt().coerceAtLeast(1),
                        (info.size.height / factor).toInt().coerceAtLeast(1),
                    )
                }
            }
        val out = ByteArrayOutputStream()
        try {
            if (!image.compress(Bitmap.CompressFormat.JPEG, 88, out)) {
                throw AgentProblem(
                    tr(en, "Не удалось прочитать снимок.", "Could not encode image.")
                )
            }
        } finally {
            image.recycle()
        }
        return "data:image/jpeg;base64," + Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
    }

    private suspend fun call(make: () -> JSONObject): JSONObject =
        exchange(null, make).firstOrNull()
            ?: throw AgentProblem(
                tr(
                    useEnglish,
                    "Нет ответа от ядра FlashAgent.",
                    "No response from FlashAgent core.",
                )
            )

    private fun exchange(
        answers: Channel<ReviewAnswer>?,
        make: () -> JSONObject,
    ): Flow<JSONObject> =
        callbackFlow {
            var pair: Array<ParcelFileDescriptor>? = null
            val worker =
                launch(Dispatchers.IO) {
                    try {
                        val bytes = make().toString().toByteArray()
                        if (bytes.size > 6 * 1024 * 1024) {
                            throw AgentProblem(
                                tr(
                                    useEnglish,
                                    "Слишком большой запрос. Начни новый чат.",
                                    "Request is too large. Start a new chat.",
                                )
                            )
                        }
                        val socketPair = ParcelFileDescriptor.createSocketPair()
                        pair = socketPair
                        val input = FileInputStream(socketPair[0].fileDescriptor)
                        val output = FileOutputStream(socketPair[0].fileDescriptor)
                        NativeAgent.start(socketPair[1].detachFd())

                        DataOutputStream(output).apply {
                            writeInt(bytes.size)
                            write(bytes)
                            flush()
                        }

                        val sender =
                            answers?.let { channel ->
                                launch(Dispatchers.IO) {
                                    for (ans in channel) {
                                        val payload =
                                            when {
                                                ans.steer != null ->
                                                    JSONObject().put("steer", ans.steer)
                                                ans.child != null ->
                                                    JSONObject()
                                                        .put("child", ans.child)
                                                        .put("stop", !ans.allow)
                                                        .put("message", ans.token)
                                                else ->
                                                    JSONObject()
                                                        .put("decision", ans.token)
                                                        .put("allow", ans.allow)
                                            }
                                        synchronized(output) {
                                            output.write((payload.toString() + "\n").toByteArray())
                                            output.flush()
                                        }
                                    }
                                }
                            }

                        val reader = input.bufferedReader()
                        while (isActive) {
                            val line = reader.readLine() ?: break
                            val obj =
                                try {
                                    JSONObject(line)
                                } catch (_: Exception) {
                                    throw AgentProblem(
                                        tr(
                                            useEnglish,
                                            "Повреждённый ответ от ядра FlashAgent.",
                                            "Malformed response from FlashAgent core.",
                                        )
                                    )
                                }
                            if (obj.has("adb_exec")) {
                                val reqId = obj.getLong("adb_exec")
                                val cmd = obj.optString("command", "")
                                launch(Dispatchers.IO) {
                                    val (exitCode, text) = LocalAdbManager.get(context).execShell(cmd)
                                    val reply =
                                        JSONObject()
                                            .put("adb_result", reqId)
                                            .put("exit", exitCode)
                                            .put("output", text)
                                    runCatching {
                                        synchronized(output) {
                                            output.write((reply.toString() + "\n").toByteArray())
                                            output.flush()
                                        }
                                    }
                                }
                                continue
                            }
                            send(obj)
                        }
                        sender?.cancel()
                        close()
                    } catch (e: Exception) {
                        close(e)
                    } catch (e: LinkageError) {
                        close(
                            AgentProblem(
                                tr(
                                    useEnglish,
                                    "Не удалось загрузить ядро FlashAgent.",
                                    "Failed to load FlashAgent core.",
                                )
                            )
                        )
                    }
                }
            awaitClose {
                worker.cancel()
                pair?.let { socketPair ->
                    runCatching { Os.shutdown(socketPair[0].fileDescriptor, OsConstants.SHUT_RDWR) }
                    socketPair.forEach { fd -> runCatching { fd.close() } }
                }
            }
        }
            .flowOn(Dispatchers.IO)
}
