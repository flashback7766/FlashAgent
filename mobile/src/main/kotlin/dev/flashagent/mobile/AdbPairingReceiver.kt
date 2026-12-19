package dev.flashagent.mobile

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.RemoteInput
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Shizuku-style notification pairing flow for native Wireless ADB (powers `android_sh`):
 * user opens Developer Options → "Pair device with pairing code", pulls down
 * the notification shade, types the 6-digit code inline, and we auto-discover
 * both mDNS ports and pair + connect natively via `LocalAdbManager`.
 */
class AdbPairingReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == ACTION_CANCEL) {
            dismiss(context)
            return
        }
        if (intent.action != ACTION_PAIR_CODE) return
        val code =
            RemoteInput.getResultsFromIntent(intent)
                ?.getCharSequence(KEY_PAIR_CODE)
                ?.toString()
                ?.filter { it.isDigit() }
                .orEmpty()
        val en = resolveEnglish(context)
        if (code.length < 6) {
            showPrompt(
                context,
                errorHint = tr(en, "Нужен 6-значный код", "A 6-digit code is required"),
            )
            return
        }
        val pending = goAsync()
        val appCtx = context.applicationContext
        showStatus(
            appCtx,
            tr(en, "Ищу порт сопряжения и подключаюсь…", "Finding pairing port and connecting…"),
        )

        CoroutineScope(Dispatchers.IO).launch {
            try {
                val completed =
                    withTimeoutOrNull(8_000L) {
                        val mgr = LocalAdbManager.get(appCtx)
                        val prefs = appCtx.getSharedPreferences("wireless_adb", Context.MODE_PRIVATE)
                        val pairPort =
                            AdbDiscovery.findPort(
                                appCtx,
                                AdbDiscovery.SERVICE_PAIRING,
                                timeoutMs = 4_000L,
                            )
                        if (pairPort == null || !AdbDiscovery.isLocalPortValid(pairPort)) {
                            showPrompt(
                                appCtx,
                                errorHint =
                                    tr(
                                        en,
                                        "Не нашёл порт сопряжения. Открой окно с кодом и повтори.",
                                        "Pairing port not found. Open the pairing code dialog and retry.",
                                    ),
                            )
                            return@withTimeoutOrNull true
                        }
                        val pairRes = mgr.pairDevice("127.0.0.1", pairPort, code)
                        if (pairRes.isFailure) {
                            val msg =
                                pairRes.exceptionOrNull()?.message?.take(120)
                                    ?: tr(en, "Ошибка сопряжения", "Pairing failed")
                            showPrompt(appCtx, errorHint = msg)
                            return@withTimeoutOrNull true
                        }
                        val connectPort =
                            AdbDiscovery.findPort(
                                appCtx,
                                AdbDiscovery.SERVICE_CONNECT,
                                timeoutMs = 2_500L,
                            )
                        val connOk =
                            if (connectPort != null && AdbDiscovery.isLocalPortValid(connectPort)) {
                                prefs.edit().putString("connectPort", connectPort.toString()).apply()
                                mgr.connectDevice("127.0.0.1", connectPort).isSuccess
                            } else {
                                mgr.autoConnectTls(1_500L).isSuccess
                            }
                        if (connOk) {
                            showStatus(
                                appCtx,
                                tr(
                                    en,
                                    "Готово! android_sh работает через ADB (uid=2000).",
                                    "Done! android_sh is running via ADB (uid=2000).",
                                ),
                                autoCancel = true,
                            )
                        } else {
                            showStatus(
                                appCtx,
                                tr(
                                    en,
                                    "Сопряжено! Открой /adb и нажми «Подключиться».",
                                    "Paired! Open /adb and tap Connect.",
                                ),
                                autoCancel = true,
                            )
                        }
                        true
                    }
                if (completed == null) {
                    showPrompt(
                        appCtx,
                        errorHint =
                            tr(
                                en,
                                "Время ожидания истекло. Повтори попытку.",
                                "Timed out waiting for Wireless ADB. Please try again.",
                            ),
                    )
                }
            } finally {
                pending.finish()
            }
        }
    }

    companion object {
        private const val CHANNEL_ID = "flashagent_adb_pair"
        private const val NOTIF_ID = 7810
        private const val KEY_PAIR_CODE = "adb_pair_code"
        const val ACTION_PAIR_CODE = "dev.flashagent.mobile.ADB_PAIR_CODE"
        const val ACTION_CANCEL = "dev.flashagent.mobile.ADB_PAIR_CANCEL"

        fun hasNotificationPermission(context: Context): Boolean =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                ContextCompat.checkSelfPermission(
                    context,
                    Manifest.permission.POST_NOTIFICATIONS,
                ) == PackageManager.PERMISSION_GRANTED
            } else {
                true
            }

        private fun ensureChannel(context: Context) {
            val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            if (nm.getNotificationChannel(CHANNEL_ID) != null) return
            val en = resolveEnglish(context)
            nm.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_ID,
                    tr(en, "Сопряжение Wireless ADB", "Wireless ADB pairing"),
                    NotificationManager.IMPORTANCE_HIGH,
                ).apply {
                    description =
                        tr(
                            en,
                            "Позволяет ввести 6-значный код сопряжения прямо из шторки уведомлений",
                            "Lets you enter the 6-digit pairing code directly from the notification shade",
                        )
                    setSound(null, null)
                }
            )
        }

        fun showPrompt(context: Context, errorHint: String? = null) {
            if (!hasNotificationPermission(context)) return
            val en = resolveEnglish(context)
            ensureChannel(context)
            val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            val replyIntent =
                Intent(context, AdbPairingReceiver::class.java).setAction(ACTION_PAIR_CODE)
            val replyPending =
                PendingIntent.getBroadcast(
                    context,
                    10,
                    replyIntent,
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
                )
            val cancelIntent =
                Intent(context, AdbPairingReceiver::class.java).setAction(ACTION_CANCEL)
            val cancelPending =
                PendingIntent.getBroadcast(
                    context,
                    11,
                    cancelIntent,
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                )
            val remoteInput =
                RemoteInput.Builder(KEY_PAIR_CODE)
                    .setLabel(tr(en, "6-значный код сопряжения", "6-digit pairing code"))
                    .build()
            val action =
                NotificationCompat.Action.Builder(0, tr(en, "Ввести код", "Enter code"), replyPending)
                    .addRemoteInput(remoteInput)
                    .setAllowGeneratedReplies(false)
                    .build()
            val text =
                errorHint
                    ?: tr(
                        en,
                        "Открой «Подключить устройство с помощью кода» и введи 6 цифр здесь",
                        "Open \"Pair device with pairing code\" and enter the 6 digits here",
                    )
            val notif =
                NotificationCompat.Builder(context, CHANNEL_ID)
                    .setSmallIcon(R.drawable.flash)
                    .setContentTitle(tr(en, "android_sh · Сопряжение ADB", "android_sh · ADB pairing"))
                    .setContentText(text)
                    .setStyle(NotificationCompat.BigTextStyle().bigText(text))
                    .setOngoing(errorHint == null)
                    .setPriority(NotificationCompat.PRIORITY_HIGH)
                    .addAction(action)
                    .addAction(0, tr(en, "Закрыть", "Dismiss"), cancelPending)
                    .build()
            runCatching { nm.notify(NOTIF_ID, notif) }
        }

        fun showStatus(context: Context, text: String, autoCancel: Boolean = false) {
            if (!hasNotificationPermission(context)) return
            ensureChannel(context)
            val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            val openIntent =
                Intent(context, MainActivity::class.java).apply {
                    flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
                }
            val openPending =
                PendingIntent.getActivity(
                    context,
                    12,
                    openIntent,
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                )
            val en = resolveEnglish(context)
            val notif =
                NotificationCompat.Builder(context, CHANNEL_ID)
                    .setSmallIcon(R.drawable.flash)
                    .setContentTitle(tr(en, "android_sh · Беспроводной ADB", "android_sh · Wireless ADB"))
                    .setContentText(text)
                    .setOngoing(!autoCancel)
                    .setAutoCancel(autoCancel)
                    .setContentIntent(openPending)
                    .setPriority(NotificationCompat.PRIORITY_HIGH)
                    .build()
            runCatching { nm.notify(NOTIF_ID, notif) }
        }

        fun dismiss(context: Context) {
            val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            nm.cancel(NOTIF_ID)
        }
    }
}
