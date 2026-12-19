package dev.flashagent.mobile

import android.content.Context
import android.content.Intent
import android.provider.Settings
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun AdbSheet(vm: Demo) {
    val context = LocalContext.current
    val en = LocalEnglish.current
    val scope = rememberCoroutineScope()
    var adb by remember(context) { mutableStateOf<LocalAdbManager?>(null) }
    val prefs = remember(context) { context.getSharedPreferences("wireless_adb", Context.MODE_PRIVATE) }

    var host by remember { mutableStateOf(prefs.getString("host", "127.0.0.1") ?: "127.0.0.1") }
    var pairPort by remember { mutableStateOf(prefs.getString("pairPort", "") ?: "") }
    var pairCode by remember { mutableStateOf("") }
    var connectPort by remember { mutableStateOf(prefs.getString("connectPort", "") ?: "") }
    var livePairPort by remember { mutableStateOf<Int?>(null) }
    var liveConnectPort by remember { mutableStateOf<Int?>(null) }
    var showManual by remember { mutableStateOf(false) }

    var connected by remember { mutableStateOf(LocalAdbManager.isConnectedNow()) }
    var busy by remember { mutableStateOf(false) }
    var status by remember { mutableStateOf<String?>(null) }
    var output by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(context) {
        val mgr = withContext(Dispatchers.IO) { LocalAdbManager.get(context) }
        adb = mgr
        connected = mgr.isConnected
    }

    fun savePrefs() {
        prefs.edit()
            .putString("host", host.trim().ifBlank { "127.0.0.1" })
            .putString("pairPort", pairPort.trim())
            .putString("connectPort", connectPort.trim())
            .apply()
    }

    fun openDevSettings() {
        val dev =
            Intent(Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val fallback = Intent(Settings.ACTION_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        runCatching { context.startActivity(dev) }
            .onFailure { runCatching { context.startActivity(fallback) } }
    }

    DisposableEffect(context) {
        val stopPair = AdbDiscovery.watch(context, AdbDiscovery.SERVICE_PAIRING) { port ->
            scope.launch(Dispatchers.Main) {
                livePairPort = port
                if (port != null) pairPort = port.toString()
            }
        }
        val stopConn = AdbDiscovery.watch(context, AdbDiscovery.SERVICE_CONNECT) { port ->
            scope.launch(Dispatchers.Main) {
                liveConnectPort = port
                if (port != null) connectPort = port.toString()
            }
        }
        onDispose {
            stopPair()
            stopConn()
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(11.dp)) {
        FlashCard(
            highlighted = connected,
            borderColor = if (connected) mint.copy(0.45f) else edge,
        ) {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Glyph(
                        if (connected) Icons.Rounded.VerifiedUser else Icons.Rounded.Wifi,
                        if (connected) mint else accent,
                    )
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Text("android_sh · ADB", fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
                            FlashBadge(
                                if (connected) tr(en, "uid=2000", "uid=2000")
                                else tr(en, "обычный sh", "normal sh"),
                                if (connected) mint else muted,
                            )
                        }
                        Text(
                            if (connected) {
                                tr(
                                    en,
                                    "Wireless ADB активен. Все вызовы android_sh выполняются с правами adb shell.",
                                    "Wireless ADB active. All android_sh calls run with adb shell privileges.",
                                )
                            } else {
                                tr(
                                    en,
                                    "Встроенное расширение android_sh без Linux-песочницы, ПК и root.",
                                    "Built-in android_sh extension — no Linux sandbox, PC or root needed.",
                                )
                            },
                            fontSize = 12.sp,
                            color = muted,
                            lineHeight = 16.sp,
                        )
                    }
                }
                if (liveConnectPort != null || livePairPort != null) {
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        liveConnectPort?.let { FlashBadge("adb:$it", mint) }
                        livePairPort?.let { FlashBadge("pair:$it", accent) }
                    }
                }
            }
        }

        FlashButton(
            text = tr(en, "Сопряжение через уведомление", "Pair via notification"),
            icon = Icons.Rounded.NotificationsActive,
            primary = !connected && liveConnectPort == null,
            enabled = !busy,
            modifier = Modifier.fillMaxWidth(),
            onClick = {
                if (!AdbPairingReceiver.hasNotificationPermission(context)) {
                    error =
                        tr(
                            en,
                            "Разреши уведомления для FlashAgent, чтобы ввести код сопряжения из шторки.",
                            "Grant notification permission to FlashAgent to enter the pairing code from the shade.",
                        )
                    return@FlashButton
                }
                error = null
                AdbPairingReceiver.showPrompt(context)
                status =
                    tr(
                        en,
                        "Открой «Отладка по Wi-Fi → Код сопряжения» и введи 6 цифр прямо в уведомлении.",
                        "Open Wireless debugging → Pair code and enter 6 digits in the notification.",
                    )
                openDevSettings()
            },
        )

        FlashButton(
            text =
                liveConnectPort?.let {
                    tr(en, "Подключиться автоматически (:$it)", "Auto-connect (:$it)")
                } ?: tr(en, "Найти и подключиться", "Discover & connect"),
            icon = Icons.Rounded.Link,
            primary = !connected && liveConnectPort != null,
            loading = busy,
            enabled = !busy && !connected,
            modifier = Modifier.fillMaxWidth(),
            onClick = {
                val mgr = adb ?: return@FlashButton
                busy = true
                error = null
                status = tr(en, "Подключаюсь к Wireless debugging…", "Connecting to Wireless debugging…")
                scope.launch {
                    try {
                        val port = liveConnectPort ?: connectPort.toIntOrNull()
                        val res =
                            if (port != null && AdbDiscovery.isLocalPortValid(port)) {
                                connectPort = port.toString()
                                savePrefs()
                                mgr.connectDevice(host.trim().ifBlank { "127.0.0.1" }, port)
                            } else {
                                mgr.autoConnectTls(6_000L)
                            }
                        connected = mgr.isConnected
                        res.onSuccess {
                            status = tr(en, "ADB подключён! android_sh теперь с правами shell.", "ADB connected! android_sh now has shell privileges.")
                        }.onFailure {
                            error = it.message ?: tr(en, "Не удалось подключиться.", "Could not connect.")
                            status = null
                        }
                    } finally {
                        busy = false
                    }
                }
            },
        )

        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FlashButton(
                text = tr(en, "Тест id", "Test id"),
                primary = false,
                enabled = !busy && connected,
                modifier = Modifier.weight(1f),
            ) {
                val mgr = adb ?: return@FlashButton
                busy = true
                error = null
                scope.launch {
                    try {
                        val (code, text) = mgr.execShell("id")
                        output = text.trim()
                        status = tr(en, "Код выхода: $code", "Exit code: $code")
                        connected = mgr.isConnected
                    } finally {
                        busy = false
                    }
                }
            }
            if (connected) {
                FlashButton(
                    text = tr(en, "Отключить", "Disconnect"),
                    primary = false,
                    danger = true,
                    enabled = !busy,
                ) {
                    val mgr = adb ?: return@FlashButton
                    busy = true
                    scope.launch {
                        try {
                            mgr.disconnectDevice()
                            connected = false
                            status = tr(en, "ADB отключён. android_sh вернулся в обычный /system/bin/sh.", "ADB disconnected. android_sh reverted to /system/bin/sh.")
                        } finally {
                            busy = false
                        }
                    }
                }
            } else {
                FlashButton(
                    text = tr(en, "Вручную", "Manual"),
                    primary = false,
                    icon = if (showManual) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                ) {
                    showManual = !showManual
                }
            }
        }

        AnimatedVisibility(showManual) {
            FlashCard(backgroundColor = elevated, radius = 14.dp) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        FlashField(
                            value = pairPort,
                            onValueChange = { pairPort = it.filter { c -> c.isDigit() } },
                            label = tr(en, "Порт сопряж.", "Pair port"),
                            placeholder = livePairPort?.toString() ?: "37123",
                            mono = true,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                            modifier = Modifier.weight(1f),
                        )
                        FlashField(
                            value = pairCode,
                            onValueChange = { pairCode = it.filter { c -> c.isDigit() }.take(6) },
                            label = tr(en, "Код (6 цифр)", "Code (6 digits)"),
                            placeholder = "123456",
                            mono = true,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                            modifier = Modifier.weight(1f),
                        )
                    }
                    FlashButton(
                        text = tr(en, "Сопрячь (pair)", "Pair"),
                        primary = false,
                        enabled = !busy && pairPort.isNotBlank() && pairCode.length >= 6,
                        modifier = Modifier.fillMaxWidth(),
                        onClick = {
                            val mgr = adb ?: return@FlashButton
                            val p = pairPort.toIntOrNull()
                            if (p == null || !AdbDiscovery.isLocalPortValid(p)) {
                                error =
                                    tr(
                                        en,
                                        "Некорректный порт сопряжения (1..65535).",
                                        "Invalid pairing port (1..65535).",
                                    )
                                return@FlashButton
                            }
                            savePrefs()
                            busy = true
                            error = null
                            scope.launch {
                                try {
                                    val res = mgr.pairDevice(host.trim().ifBlank { "127.0.0.1" }, p, pairCode.trim())
                                    res.onSuccess {
                                        status = tr(en, "Сопряжено!", "Paired!")
                                        pairCode = ""
                                    }.onFailure { error = it.message }
                                } finally {
                                    busy = false
                                }
                            }
                        },
                    )
                    HorizontalDivider(color = edge)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        FlashField(
                            value = host,
                            onValueChange = { host = it.trim() },
                            label = tr(en, "Хост", "Host"),
                            placeholder = "127.0.0.1",
                            mono = true,
                            modifier = Modifier.weight(1.2f),
                        )
                        FlashField(
                            value = connectPort,
                            onValueChange = { connectPort = it.filter { c -> c.isDigit() } },
                            label = tr(en, "Порт adb", "ADB port"),
                            placeholder = liveConnectPort?.toString() ?: "41235",
                            mono = true,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                            modifier = Modifier.weight(1f),
                        )
                    }
                    FlashButton(
                        text = tr(en, "Подключить (connect)", "Connect"),
                        primary = false,
                        enabled = !busy && connectPort.isNotBlank(),
                        modifier = Modifier.fillMaxWidth(),
                        onClick = {
                            val mgr = adb ?: return@FlashButton
                            val p = connectPort.toIntOrNull()
                            if (p == null || !AdbDiscovery.isLocalPortValid(p)) {
                                error =
                                    tr(
                                        en,
                                        "Некорректный порт ADB (1..65535).",
                                        "Invalid ADB port (1..65535).",
                                    )
                                return@FlashButton
                            }
                            savePrefs()
                            busy = true
                            error = null
                            scope.launch {
                                try {
                                    val res = mgr.connectDevice(host.trim().ifBlank { "127.0.0.1" }, p)
                                    connected = mgr.isConnected
                                    res.onSuccess {
                                        status = tr(en, "Подключено!", "Connected!")
                                    }.onFailure { error = it.message }
                                } finally {
                                    busy = false
                                }
                            }
                        },
                    )
                }
            }
        }

        status?.let { Text(it, fontSize = 12.5.sp, color = muted) }
        error?.let { Text(it, fontSize = 12.5.sp, color = MaterialTheme.colorScheme.error) }
        AnimatedVisibility(!output.isNullOrBlank()) {
            FlashCard(radius = FlashRadius.Code, backgroundColor = MaterialTheme.colorScheme.background) {
                Text(
                    output.orEmpty(),
                    Modifier.padding(12.dp),
                    fontFamily = FontFamily.Monospace,
                    fontSize = 12.sp,
                    lineHeight = 16.sp,
                    color = ink,
                )
            }
        }
    }
}
