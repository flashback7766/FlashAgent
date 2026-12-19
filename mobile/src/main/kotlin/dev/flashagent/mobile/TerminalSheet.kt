package dev.flashagent.mobile

import android.content.ClipData
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.toClipEntry
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private val ansiRegex = Regex("""\u001B\[[0-?]*[ -/]*[@-~]""")

internal fun stripAnsi(input: String): String = ansiRegex.replace(input, "")

data class TerminalEntry(
    val env: String,
    val command: String,
    val exitCode: Int?,
    val output: String,
    val elapsedMs: Long,
)

@Composable
internal fun TerminalSheet(vm: Demo, close: () -> Unit) {
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val en = LocalEnglish.current
    val scope = rememberCoroutineScope()
    val sandbox = remember(context) { LinuxSandbox(context) }

    var useAlpine by remember(vm.sandboxInstalled) { mutableStateOf(vm.sandboxInstalled) }
    var activePkgMgr by remember { mutableStateOf("apk") }
    var command by remember { mutableStateOf("") }
    var running by remember { mutableStateOf(false) }
    var activeProc by remember { mutableStateOf<Process?>(null) }
    val entries = vm.terminalEntries

    LaunchedEffect(sandbox, vm.sandboxInstalled, vm.activeDistroName) {
        activePkgMgr = withContext(Dispatchers.IO) { sandbox.activeDistro.pkgMgr }
    }

    DisposableEffect(Unit) {
        onDispose {
            runCatching { activeProc?.destroyForcibly() }
            activeProc = null
        }
    }

    val wsPath = vm.chat.project.path.ifBlank { vm.workspacePath }
    val wsDir = remember(wsPath) { wsPath.takeIf { it.isNotBlank() }?.let(::File)?.takeIf { it.isDirectory } }

    fun stopActive() {
        runCatching { activeProc?.destroyForcibly() }
        activeProc = null
    }

    fun execute(raw: String) {
        val cmd = raw.trim()
        if (cmd.isEmpty() || running) return
        running = true
        command = ""

        scope.launch {
            val (alpine, envLabel) =
                withContext(Dispatchers.IO) {
                    val installed = useAlpine && sandbox.isInstalled
                    val label = if (installed) sandbox.activeDistro.shortName.lowercase() else "android"
                    installed to label
                }
            if (!isActive) {
                running = false
                return@launch
            }
            entries.add(0, TerminalEntry(envLabel, cmd, null, "", 0L))
            if (entries.size > 25) entries.removeAt(entries.lastIndex)

            val started = System.currentTimeMillis()
            val buf = StringBuilder()
            var code = -1
            try {
                withContext(Dispatchers.IO) {
                    try {
                        val proc = sandbox.startStream(cmd, alpine, wsDir)
                        activeProc = proc
                        proc.inputStream.bufferedReader().use { reader ->
                            var lastPublish = 0L
                            val lineBuf = CharArray(1024)
                            while (isActive) {
                                val n = reader.read(lineBuf)
                                if (n < 0) break
                                buf.append(lineBuf, 0, n)
                                if (buf.length > 24_000) {
                                    buf.delete(0, buf.length - 20_000)
                                }
                                val now = System.currentTimeMillis()
                                if (now - lastPublish >= 120L) {
                                    lastPublish = now
                                    val snap = stripAnsi(buf.toString()).trimEnd()
                                    withContext(Dispatchers.Main) {
                                        if (isActive && entries.isNotEmpty() && entries[0].exitCode == null) {
                                            entries[0] = entries[0].copy(output = snap, elapsedMs = now - started)
                                        }
                                    }
                                }
                            }
                        }
                        code = proc.waitFor()
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        if (buf.isEmpty()) {
                            buf.append(e.message ?: tr(en, "Ошибка запуска", "Launch failed"))
                        }
                    } finally {
                        activeProc = null
                    }
                }
                val elapsed = (System.currentTimeMillis() - started).coerceAtLeast(1L)
                val finalOut = stripAnsi(buf.toString()).trimEnd().takeLast(16_000)
                if (isActive && entries.isNotEmpty() && entries[0].exitCode == null) {
                    entries[0] = entries[0].copy(exitCode = code, output = finalOut, elapsedMs = elapsed)
                }
            } finally {
                running = false
            }
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(11.dp)) {
        if (vm.sandboxInstalled) {
            FlashSegment(
                options = listOf(true to "${vm.activeDistroName} Linux", false to "Android sh"),
                selected = useAlpine,
                onSelect = { useAlpine = it },
            )
        } else {
            FlashCard(backgroundColor = elevated, radius = FlashRadius.Control) {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Icon(Icons.Rounded.Android, null, Modifier.size(17.dp), tint = muted)
                    Text(
                        "Android /system/bin/sh · ${displayPath(wsPath).ifBlank { "~" }}",
                        Modifier.weight(1f),
                        fontSize = 12.sp,
                        fontFamily = FontFamily.Monospace,
                        color = muted,
                    )
                    FlashPill(label = tr(en, "Linux", "Linux")) { vm.panel = Panel.Sandbox }
                }
            }
        }

        val quick =
            if (useAlpine && vm.sandboxInstalled) {
                listOf("ls -la", "git status", "pwd", "uname -a", "$activePkgMgr --version")
            } else {
                listOf("ls -la", "pwd", "uname -a", "df -h", "getprop ro.build.version.release")
            }
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            quick.forEach { q ->
                FlashPill(label = q, mono = true) { execute(q) }
            }
        }

        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.Bottom,
        ) {
            FlashField(
                value = command,
                onValueChange = { command = it },
                placeholder = if (useAlpine && vm.sandboxInstalled) "git status, python3, $activePkgMgr…" else "ls -la, getprop…",
                leadingIcon = Icons.Rounded.Terminal,
                mono = true,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                modifier = Modifier.weight(1f),
            )
            if (running) {
                FlashButton(
                    text = tr(en, "Стоп", "Stop"),
                    primary = true,
                    danger = true,
                    icon = Icons.Rounded.Stop,
                ) {
                    stopActive()
                }
            } else {
                FlashButton(
                    text = tr(en, "Пуск", "Run"),
                    enabled = command.isNotBlank(),
                ) {
                    execute(command)
                }
            }
        }

        if (entries.isNotEmpty()) {
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                FlashSectionLabel(tr(en, "История вывода (${entries.size})", "Output history (${entries.size})"))
                FlashPill(label = tr(en, "Очистить", "Clear"), icon = Icons.Rounded.DeleteSweep) {
                    if (!running) entries.clear()
                }
            }
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                entries.forEach { entry ->
                    val live = entry.exitCode == null
                    val ok = entry.exitCode == 0
                    FlashCard(radius = FlashRadius.Code, backgroundColor = panel, borderColor = edge) {
                        Column(
                            Modifier.fillMaxWidth().padding(12.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Row(
                                Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                Text(
                                    "$ ${entry.command}",
                                    Modifier.weight(1f),
                                    fontFamily = FontFamily.Monospace,
                                    fontSize = 12.5.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    color = ink,
                                )
                                FlashBadge(entry.env, muted)
                                FlashBadge(
                                    if (live) tr(en, "выполн…", "run…") else tr(en, "код ${entry.exitCode}", "exit ${entry.exitCode}"),
                                    when {
                                        live -> accent
                                        ok -> mint
                                        else -> MaterialTheme.colorScheme.error
                                    },
                                )
                            }
                            if (entry.output.isNotBlank()) {
                                Box(
                                    Modifier.fillMaxWidth()
                                        .clip(RoundedCornerShape(9.dp))
                                        .background(MaterialTheme.colorScheme.background)
                                        .border(0.8.dp, edge, RoundedCornerShape(9.dp))
                                        .padding(10.dp)
                                ) {
                                    SelectionContainer {
                                        Text(
                                            entry.output,
                                            fontFamily = FontFamily.Monospace,
                                            fontSize = 11.5.sp,
                                            lineHeight = 16.5.sp,
                                            color = ink.copy(0.92f),
                                        )
                                    }
                                }
                            } else if (!live) {
                                Text(
                                    tr(
                                        en,
                                        "Выполнено без вывода (${entry.elapsedMs} мс)",
                                        "Completed with no output (${entry.elapsedMs} ms)",
                                    ),
                                    fontSize = 11.5.sp,
                                    color = muted,
                                )
                            }
                            if (!live) {
                                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                    FlashPill(label = tr(en, "Повтор", "Retry"), icon = Icons.Rounded.Refresh) {
                                        execute(entry.command)
                                    }
                                    FlashPill(label = tr(en, "Копировать", "Copy"), icon = Icons.Rounded.ContentCopy) {
                                        scope.launch {
                                            val full = "$ ${entry.command}\n${entry.output}".trim()
                                            clipboard.setClipEntry(
                                                ClipData.newPlainText("Terminal", full).toClipEntry()
                                            )
                                            Toast.makeText(
                                                context,
                                                tr(en, "Скопировано", "Copied"),
                                                Toast.LENGTH_SHORT,
                                            ).show()
                                        }
                                    }
                                    FlashPill(
                                        label = tr(en, "В чат агенту", "Send to chat"),
                                        icon = Icons.Rounded.AutoAwesome,
                                        selected = !ok,
                                    ) {
                                        val snippet = buildString {
                                            append(
                                                tr(
                                                    en,
                                                    "Команда (${entry.env}, exit ${entry.exitCode}):\n```sh\n",
                                                    "Command (${entry.env}, exit ${entry.exitCode}):\n```sh\n",
                                                )
                                            )
                                            append(entry.command)
                                            append("\n```")
                                            if (entry.output.isNotBlank()) {
                                                append(
                                                    tr(
                                                        en,
                                                        "\nВывод:\n```\n",
                                                        "\nOutput:\n```\n",
                                                    )
                                                )
                                                append(entry.output.take(3000))
                                                append("\n```")
                                            }
                                        }
                                        vm.chat.draft =
                                            if (vm.chat.draft.isBlank()) snippet
                                            else "${vm.chat.draft}\n\n$snippet"
                                        close()
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
