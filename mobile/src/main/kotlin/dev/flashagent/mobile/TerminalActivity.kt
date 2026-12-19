package dev.flashagent.mobile

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.graphics.Typeface
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.inputmethod.InputMethodManager
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.termux.terminal.TerminalColors
import com.termux.terminal.TerminalEmulator
import com.termux.terminal.TerminalSession
import com.termux.terminal.TerminalSessionClient
import com.termux.view.TerminalView
import com.termux.view.TerminalViewClient
import java.io.File
import java.util.Properties

/**
 * Full-screen interactive PTY Linux terminal powered by the Termux engine
 * (`terminal-emulator` + `terminal-view`), connected directly to FlashAgent's
 * multi-distro proot sandboxes and Android shell.
 */
class TerminalActivity : ComponentActivity() {
    companion object {
        private const val EXTRA_WORKSPACE = "workspace"
        private const val EXTRA_DISTRO = "distro"

        fun launch(context: Context, workspacePath: String = "", distroId: String? = null) {
            val intent =
                Intent(context, TerminalActivity::class.java).apply {
                    putExtra(EXTRA_WORKSPACE, workspacePath)
                    if (!distroId.isNullOrBlank()) putExtra(EXTRA_DISTRO, distroId)
                }
            context.startActivity(intent)
        }
    }

    private data class TerminalTab(
        val id: String,
        val label: String,
        val session: TerminalSession,
    )

    private val tabs = mutableStateListOf<TerminalTab>()
    private var activeTabIndex by mutableIntStateOf(0)
    private var fontSizePx by mutableIntStateOf(30)
    private var ctrlArmed by mutableStateOf(false)
    private var ctrlLocked by mutableStateOf(false)
    private var altArmed by mutableStateOf(false)
    private var altLocked by mutableStateOf(false)
    private var titleTick by mutableIntStateOf(0)
    private var terminalViewRef: TerminalView? = null
    private lateinit var sandbox: LinuxSandbox
    private var workspaceDir: File? = null

    private fun applyObsidianColorScheme() {
        val props =
            Properties().apply {
                setProperty("background", "#0b0b0d")
                setProperty("foreground", "#f1f1f4")
                setProperty("cursor", "#e8e8ee")
                setProperty("color0", "#18181d")
                setProperty("color1", "#e56b6b")
                setProperty("color2", "#4db38b")
                setProperty("color3", "#f5b942")
                setProperty("color4", "#6b93e0")
                setProperty("color5", "#9b87e6")
                setProperty("color6", "#56c2d6")
                setProperty("color7", "#d4d4dc")
                setProperty("color8", "#5a5a66")
                setProperty("color9", "#ff8585")
                setProperty("color10", "#68d3a8")
                setProperty("color11", "#ffd06b")
                setProperty("color12", "#8cb2ff")
                setProperty("color13", "#b8a6ff")
                setProperty("color14", "#7ee0f2")
                setProperty("color15", "#ffffff")
            }
        runCatching { TerminalColors.COLOR_SCHEME.updateWith(props) }
    }

    private fun clipboardManager(): ClipboardManager =
        getSystemService(CLIPBOARD_SERVICE) as ClipboardManager

    private fun copyText(text: String) {
        if (text.isEmpty()) return
        clipboardManager().setPrimaryClip(ClipData.newPlainText("FlashAgent Terminal", text))
    }

    private fun pasteIntoActive() {
        val session = tabs.getOrNull(activeTabIndex)?.session ?: return
        val text = clipboardManager().primaryClip?.getItemAt(0)?.coerceToText(this)?.toString() ?: return
        if (text.isNotEmpty()) {
            session.emulator?.paste(text) ?: session.write(text)
        }
    }

    private val sessionClient =
        object : TerminalSessionClient {
            override fun onTextChanged(changedSession: TerminalSession) {
                runOnUiThread {
                    if (tabs.getOrNull(activeTabIndex)?.session === changedSession) {
                        terminalViewRef?.onScreenUpdated()
                    }
                }
            }

            override fun onTitleChanged(changedSession: TerminalSession) {
                runOnUiThread { titleTick++ }
            }

            override fun onSessionFinished(finishedSession: TerminalSession) {
                runOnUiThread {
                    val idx = tabs.indexOfFirst { it.session === finishedSession }
                    if (idx >= 0) {
                        if (tabs.size > 1) {
                            tabs.removeAt(idx)
                            activeTabIndex = activeTabIndex.coerceIn(0, tabs.lastIndex)
                            tabs.getOrNull(activeTabIndex)?.session?.let { s ->
                                terminalViewRef?.attachSession(s)
                            }
                        } else {
                            finish()
                        }
                    }
                }
            }

            override fun onCopyTextToClipboard(session: TerminalSession, text: String?) {
                if (!text.isNullOrEmpty()) copyText(text)
            }

            override fun onPasteTextFromClipboard(session: TerminalSession?) {
                pasteIntoActive()
            }

            override fun onBell(session: TerminalSession) {}

            override fun onColorsChanged(session: TerminalSession) {
                runOnUiThread { terminalViewRef?.onScreenUpdated() }
            }

            override fun onTerminalCursorStateChange(state: Boolean) {
                runOnUiThread { terminalViewRef?.setTerminalCursorBlinkerState(state, true) }
            }

            override fun setTerminalShellPid(session: TerminalSession, pid: Int) {}

            override fun getTerminalCursorStyle(): Int = TerminalEmulator.TERMINAL_CURSOR_STYLE_BAR

            override fun logError(tag: String?, message: String?) {}
            override fun logWarn(tag: String?, message: String?) {}
            override fun logInfo(tag: String?, message: String?) {}
            override fun logDebug(tag: String?, message: String?) {}
            override fun logVerbose(tag: String?, message: String?) {}
            override fun logStackTraceWithMessage(tag: String?, message: String?, e: Exception?) {}
            override fun logStackTrace(tag: String?, e: Exception?) {}
        }

    private fun showSoftKeyboard() {
        val v = terminalViewRef ?: return
        v.requestFocus()
        val imm = getSystemService(INPUT_METHOD_SERVICE) as? InputMethodManager
        imm?.showSoftInput(v, InputMethodManager.SHOW_IMPLICIT)
    }

    private val viewClient =
        object : TerminalViewClient {
            override fun onScale(scale: Float): Float {
                val next = (fontSizePx * scale).toInt().coerceIn(20, 64)
                if (next != fontSizePx) {
                    fontSizePx = next
                    terminalViewRef?.setTextSize(fontSizePx)
                }
                return 1f
            }

            override fun onSingleTapUp(e: MotionEvent?) {
                showSoftKeyboard()
            }

            override fun shouldBackButtonBeMappedToEscape(): Boolean = false

            override fun shouldEnforceCharBasedInput(): Boolean = false

            override fun shouldUseCtrlSpaceWorkaround(): Boolean = false

            // Returning false makes TerminalView advertise InputType.TYPE_CLASS_TEXT instead of
            // TYPE_NULL / TYPE_TEXT_VARIATION_VISIBLE_PASSWORD, keeping Gboard's top toolbar
            // (clipboard, settings, etc.) visible.
            override fun isTerminalViewSelected(): Boolean = false

            override fun copyModeChanged(copyMode: Boolean) {}

            override fun onKeyDown(keyCode: Int, e: KeyEvent?, session: TerminalSession?): Boolean = false

            override fun onKeyUp(keyCode: Int, e: KeyEvent?): Boolean = false

            override fun onLongPress(event: MotionEvent?): Boolean = false

            override fun readControlKey(): Boolean {
                val active = ctrlArmed || ctrlLocked
                if (ctrlArmed && !ctrlLocked) ctrlArmed = false
                return active
            }

            override fun readAltKey(): Boolean {
                val active = altArmed || altLocked
                if (altArmed && !altLocked) altArmed = false
                return active
            }

            override fun readShiftKey(): Boolean = false

            override fun readFnKey(): Boolean = false

            override fun onCodePoint(codePoint: Int, ctrlDown: Boolean, session: TerminalSession?): Boolean = false

            override fun onEmulatorSet() {
                terminalViewRef?.setTerminalCursorBlinkerRate(550)
                terminalViewRef?.setTerminalCursorBlinkerState(true, true)
            }

            override fun logError(tag: String?, message: String?) {}
            override fun logWarn(tag: String?, message: String?) {}
            override fun logInfo(tag: String?, message: String?) {}
            override fun logDebug(tag: String?, message: String?) {}
            override fun logVerbose(tag: String?, message: String?) {}
            override fun logStackTraceWithMessage(tag: String?, message: String?, e: Exception?) {}
            override fun logStackTrace(tag: String?, e: Exception?) {}
        }

    private fun openTab(distro: LinuxDistro?) {
        val spec = sandbox.buildInteractivePtySpec(distro = distro, workspace = workspaceDir)
        val session =
            TerminalSession(
                spec.executable,
                spec.cwd,
                spec.args,
                spec.env,
                2000,
                sessionClient,
            )
        val tab = TerminalTab(id = java.util.UUID.randomUUID().toString(), label = spec.label, session = session)
        tabs.add(tab)
        activeTabIndex = tabs.lastIndex
        terminalViewRef?.attachSession(session)
        terminalViewRef?.onScreenUpdated()
    }

    private fun closeTab(index: Int) {
        val tab = tabs.getOrNull(index) ?: return
        runCatching { tab.session.finishIfRunning() }
        if (tabs.size <= 1) {
            finish()
            return
        }
        tabs.removeAt(index)
        activeTabIndex = activeTabIndex.coerceIn(0, tabs.lastIndex)
        tabs.getOrNull(activeTabIndex)?.session?.let { s ->
            terminalViewRef?.attachSession(s)
            terminalViewRef?.onScreenUpdated()
        }
    }

    private fun sendRaw(seq: String) {
        val session = tabs.getOrNull(activeTabIndex)?.session ?: return
        session.write(seq)
    }

    private fun sendKey(keyCode: Int) {
        val v = terminalViewRef ?: return
        v.onKeyDown(keyCode, KeyEvent(KeyEvent.ACTION_DOWN, keyCode))
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(SystemBarStyle.dark(0), SystemBarStyle.dark(0))
        applyObsidianColorScheme()
        sandbox = LinuxSandbox(applicationContext)
        val wsPath = intent.getStringExtra(EXTRA_WORKSPACE).orEmpty()
        workspaceDir = wsPath.takeIf { it.isNotBlank() }?.let(::File)?.takeIf { it.isDirectory }
        val requestedDistroId = intent.getStringExtra(EXTRA_DISTRO)
        val initialDistro =
            if (!requestedDistroId.isNullOrBlank()) {
                LinuxDistro.byId(requestedDistroId).takeIf { sandbox.isInstalled(it) }
            } else {
                sandbox.activeDistro.takeIf { sandbox.isInstalled(it) }
            }
        fontSizePx = (resources.displayMetrics.density * 13.5f).toInt().coerceIn(24, 42)
        openTab(initialDistro)

        val en = resolveEnglish(this)
        setContent {
            val haptic = LocalHapticFeedback.current
            var showNewTabMenu by remember { mutableStateOf(false) }
            val installedDistros = remember(tabs.size) { sandbox.installedDistros() }

            val bg = Color(0xff0b0b0d)
            val barBg = Color(0xff131317)
            val keyBg = Color(0xff1c1c22)
            val keyActiveBg = Color(0xffe8e8ee)
            val textPrimary = Color(0xfff1f1f4)
            val textMuted = Color(0xff8c8c98)
            val hairline = Color(0xff26262e)

            fun tapHaptic() {
                haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
            }

            Surface(Modifier.fillMaxSize(), color = bg, contentColor = textPrimary) {
                Column(
                    Modifier.fillMaxSize()
                        .windowInsetsPadding(
                            WindowInsets.safeDrawing.only(
                                WindowInsetsSides.Top + WindowInsetsSides.Horizontal
                            )
                        )
                        .imePadding()
                ) {
                    // Compact Termux-style top tab & control bar
                    Row(
                        Modifier.fillMaxWidth()
                            .height(46.dp)
                            .background(barBg)
                            .padding(horizontal = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        IconButton(
                            onClick = {
                                tapHaptic()
                                finish()
                            },
                            modifier = Modifier.size(34.dp),
                        ) {
                            Icon(
                                Icons.AutoMirrored.Rounded.ArrowBack,
                                tr(en, "Назад", "Back"),
                                Modifier.size(19.dp),
                                textMuted,
                            )
                        }

                        val tabScroll = rememberScrollState()
                        Row(
                            Modifier.weight(1f)
                                .horizontalFadeMask(
                                    leftFade = 12.dp,
                                    rightFade = 16.dp,
                                    showLeft = tabScroll.canScrollBackward,
                                    showRight = tabScroll.canScrollForward,
                                )
                                .horizontalScroll(tabScroll),
                            horizontalArrangement = Arrangement.spacedBy(5.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            // Read titleTick so tab titles update live from OSC sequences
                            val tick = titleTick
                            tabs.forEachIndexed { idx, tab ->
                                val selected = idx == activeTabIndex
                                val dynTitle =
                                    remember(tick, tab.id) {
                                        tab.session.title?.trim()?.takeIf { it.isNotBlank() }
                                    }
                                Row(
                                    Modifier.height(30.dp)
                                        .clip(RoundedCornerShape(9.dp))
                                        .background(if (selected) keyBg else Color.Transparent)
                                        .clickable {
                                            tapHaptic()
                                            activeTabIndex = idx
                                            terminalViewRef?.attachSession(tab.session)
                                            terminalViewRef?.onScreenUpdated()
                                        }
                                        .padding(start = 10.dp, end = if (selected && tabs.size > 1) 4.dp else 10.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                ) {
                                    Text(
                                        dynTitle ?: "${tab.label} ${idx + 1}",
                                        fontSize = 12.sp,
                                        fontFamily = FontFamily.Monospace,
                                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                                        color = if (selected) textPrimary else textMuted,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    if (selected && tabs.size > 1) {
                                        Box(
                                            Modifier.size(20.dp)
                                                .clip(CircleShape)
                                                .clickable {
                                                    tapHaptic()
                                                    closeTab(idx)
                                                },
                                            contentAlignment = Alignment.Center,
                                        ) {
                                            Icon(
                                                Icons.Rounded.Close,
                                                tr(en, "Закрыть вкладку", "Close tab"),
                                                Modifier.size(13.dp),
                                                textMuted,
                                            )
                                        }
                                    }
                                }
                            }
                        }

                        Box {
                            IconButton(
                                onClick = {
                                    tapHaptic()
                                    if (installedDistros.size > 1) showNewTabMenu = true
                                    else openTab(installedDistros.firstOrNull())
                                },
                                modifier = Modifier.size(32.dp),
                            ) {
                                Icon(Icons.Rounded.Add, tr(en, "Новая вкладка", "New tab"), Modifier.size(19.dp), textMuted)
                            }
                            DropdownMenu(
                                expanded = showNewTabMenu,
                                onDismissRequest = { showNewTabMenu = false },
                                containerColor = keyBg,
                            ) {
                                installedDistros.forEach { d ->
                                    DropdownMenuItem(
                                        text = {
                                            Text(d.name, color = textPrimary, fontSize = 13.5.sp)
                                        },
                                        onClick = {
                                            showNewTabMenu = false
                                            openTab(d)
                                        },
                                    )
                                }
                                DropdownMenuItem(
                                    text = { Text("Android /system/bin/sh", color = textMuted, fontSize = 13.5.sp) },
                                    onClick = {
                                        showNewTabMenu = false
                                        openTab(null)
                                    },
                                )
                            }
                        }

                        IconButton(
                            onClick = {
                                tapHaptic()
                                pasteIntoActive()
                            },
                            modifier = Modifier.size(32.dp),
                        ) {
                            Icon(Icons.Rounded.ContentPaste, tr(en, "Вставить", "Paste"), Modifier.size(17.dp), textMuted)
                        }

                        IconButton(
                            onClick = {
                                tapHaptic()
                                fontSizePx = (fontSizePx - 3).coerceAtLeast(20)
                                terminalViewRef?.setTextSize(fontSizePx)
                            },
                            modifier = Modifier.size(30.dp),
                        ) {
                            Icon(Icons.Rounded.TextDecrease, tr(en, "Меньше шрифт", "Smaller font"), Modifier.size(17.dp), textMuted)
                        }
                        IconButton(
                            onClick = {
                                tapHaptic()
                                fontSizePx = (fontSizePx + 3).coerceAtMost(64)
                                terminalViewRef?.setTextSize(fontSizePx)
                            },
                            modifier = Modifier.size(30.dp),
                        ) {
                            Icon(Icons.Rounded.TextIncrease, tr(en, "Больше шрифт", "Larger font"), Modifier.size(17.dp), textMuted)
                        }
                    }

                    HorizontalDivider(thickness = 0.5.dp, color = hairline)

                    // Real Termux PTY TerminalView
                    AndroidView(
                        modifier = Modifier.weight(1f).fillMaxWidth().background(bg),
                        factory = { ctx ->
                            TerminalView(ctx, null).apply {
                                setBackgroundColor(android.graphics.Color.parseColor("#0b0b0d"))
                                setTextSize(fontSizePx)
                                setTypeface(Typeface.MONOSPACE)
                                keepScreenOn = true
                                isFocusable = true
                                isFocusableInTouchMode = true
                                setTerminalViewClient(viewClient)
                                tabs.getOrNull(activeTabIndex)?.session?.let { attachSession(it) }
                                terminalViewRef = this
                                post {
                                    requestFocus()
                                    showSoftKeyboard()
                                }
                            }
                        },
                        update = { tv ->
                            terminalViewRef = tv
                            val desired = tabs.getOrNull(activeTabIndex)?.session
                            if (desired != null && tv.currentSession !== desired) {
                                tv.attachSession(desired)
                                tv.onScreenUpdated()
                            }
                        },
                    )

                    HorizontalDivider(thickness = 0.5.dp, color = hairline)

                    // Termux-style 2-row Extra Keys bar anchored cleanly above IME or system gesture bar
                    val navBottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
                    val imeVisible = WindowInsets.ime.getBottom(androidx.compose.ui.platform.LocalDensity.current) > 0
                    Column(
                        Modifier.fillMaxWidth()
                            .background(barBg)
                            .padding(
                                start = 6.dp,
                                end = 6.dp,
                                top = 5.dp,
                                bottom = if (imeVisible) 5.dp else navBottom + 6.dp,
                            ),
                        verticalArrangement = Arrangement.spacedBy(5.dp),
                    ) {
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            ExtraKey("ESC", Modifier.weight(1f), keyBg, keyActiveBg, textPrimary) {
                                tapHaptic()
                                sendRaw("\u001B")
                            }
                            ExtraKey("/", Modifier.weight(1f), keyBg, keyActiveBg, textPrimary) {
                                tapHaptic()
                                sendRaw("/")
                            }
                            ExtraKey("-", Modifier.weight(1f), keyBg, keyActiveBg, textPrimary) {
                                tapHaptic()
                                sendRaw("-")
                            }
                            ExtraKey("|", Modifier.weight(1f), keyBg, keyActiveBg, textPrimary) {
                                tapHaptic()
                                sendRaw("|")
                            }
                            ExtraKey("HOME", Modifier.weight(1f), keyBg, keyActiveBg, textPrimary) {
                                tapHaptic()
                                sendKey(KeyEvent.KEYCODE_MOVE_HOME)
                            }
                            ExtraKey("↑", Modifier.weight(1f), keyBg, keyActiveBg, textPrimary) {
                                tapHaptic()
                                sendKey(KeyEvent.KEYCODE_DPAD_UP)
                            }
                            ExtraKey("END", Modifier.weight(1f), keyBg, keyActiveBg, textPrimary) {
                                tapHaptic()
                                sendKey(KeyEvent.KEYCODE_MOVE_END)
                            }
                            ExtraKey("PGUP", Modifier.weight(1f), keyBg, keyActiveBg, textPrimary) {
                                tapHaptic()
                                sendKey(KeyEvent.KEYCODE_PAGE_UP)
                            }
                        }
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            ExtraKey("TAB", Modifier.weight(1f), keyBg, keyActiveBg, textPrimary) {
                                tapHaptic()
                                sendRaw("\t")
                            }
                            ExtraKey(
                                label = if (ctrlLocked) "CTRL*" else "CTRL",
                                modifier = Modifier.weight(1f),
                                bg = keyBg,
                                activeBg = keyActiveBg,
                                fg = textPrimary,
                                active = ctrlArmed || ctrlLocked,
                            ) {
                                tapHaptic()
                                when {
                                    ctrlLocked -> {
                                        ctrlLocked = false
                                        ctrlArmed = false
                                    }
                                    ctrlArmed -> ctrlLocked = true
                                    else -> ctrlArmed = true
                                }
                            }
                            ExtraKey(
                                label = if (altLocked) "ALT*" else "ALT",
                                modifier = Modifier.weight(1f),
                                bg = keyBg,
                                activeBg = keyActiveBg,
                                fg = textPrimary,
                                active = altArmed || altLocked,
                            ) {
                                tapHaptic()
                                when {
                                    altLocked -> {
                                        altLocked = false
                                        altArmed = false
                                    }
                                    altArmed -> altLocked = true
                                    else -> altArmed = true
                                }
                            }
                            ExtraKey("^C", Modifier.weight(1f), keyBg, keyActiveBg, Color(0xffe56b6b)) {
                                tapHaptic()
                                sendRaw("\u0003")
                            }
                            ExtraKey("←", Modifier.weight(1f), keyBg, keyActiveBg, textPrimary) {
                                tapHaptic()
                                sendKey(KeyEvent.KEYCODE_DPAD_LEFT)
                            }
                            ExtraKey("↓", Modifier.weight(1f), keyBg, keyActiveBg, textPrimary) {
                                tapHaptic()
                                sendKey(KeyEvent.KEYCODE_DPAD_DOWN)
                            }
                            ExtraKey("→", Modifier.weight(1f), keyBg, keyActiveBg, textPrimary) {
                                tapHaptic()
                                sendKey(KeyEvent.KEYCODE_DPAD_RIGHT)
                            }
                            ExtraKey("PGDN", Modifier.weight(1f), keyBg, keyActiveBg, textPrimary) {
                                tapHaptic()
                                sendKey(KeyEvent.KEYCODE_PAGE_DOWN)
                            }
                        }
                    }
                }
            }
        }
    }

    override fun onDestroy() {
        tabs.forEach { runCatching { it.session.finishIfRunning() } }
        tabs.clear()
        terminalViewRef = null
        super.onDestroy()
    }
}

@Composable
private fun ExtraKey(
    label: String,
    modifier: Modifier = Modifier,
    bg: Color,
    activeBg: Color,
    fg: Color,
    active: Boolean = false,
    onClick: () -> Unit,
) {
    Box(
        modifier =
            modifier
                .height(34.dp)
                .clip(RoundedCornerShape(8.dp))
                .background(if (active) activeBg else bg)
                .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            fontSize = if (label.length > 3) 10.sp else 11.5.sp,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Medium,
            color = if (active) Color(0xff0b0b0d) else fg,
            maxLines = 1,
        )
    }
}
