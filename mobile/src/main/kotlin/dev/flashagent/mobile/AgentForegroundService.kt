package dev.flashagent.mobile

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat

/**
 * Keeps the active Rust agent turn and Alpine Linux proot commands alive when the
 * user switches apps or turns off the screen. Automatically stops when idle.
 */
class AgentForegroundService : Service() {
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null
    private val heartbeatHandler = Handler(Looper.getMainLooper())
    private val heartbeatRunnable =
        object : Runnable {
            override fun run() {
                if (!isRunningInForeground) return
                acquireLocks()
                heartbeatHandler.postDelayed(this, HEARTBEAT_INTERVAL_MS)
            }
        }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP_AGENT -> {
                onStopRequested?.invoke()
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_DISMISS -> {
                stopSelf()
                return START_NOT_STICKY
            }
        }
        val title = intent?.getStringExtra(EXTRA_TITLE).orEmpty().ifBlank { "FlashAgent" }
        val status =
            intent?.getStringExtra(EXTRA_STATUS).orEmpty().ifBlank {
                tr(useEnglish, "Выполняю задачу…", "Running task…")
            }
        if (!isRunningInForeground || sessionStartedAtMs <= 0L) {
            sessionStartedAtMs = System.currentTimeMillis()
        }
        ensureRunChannel(this)
        val notification = buildNotification(this, title, status)
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                ServiceCompat.startForeground(
                    this,
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE,
                )
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                ServiceCompat.startForeground(
                    this,
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
                )
            } else {
                startForeground(NOTIFICATION_ID, notification)
            }
            isRunningInForeground = true
            currentInstance = java.lang.ref.WeakReference(this)
        } catch (_: Exception) {
            isRunningInForeground = false
            stopSelf()
            return START_NOT_STICKY
        }
        acquireLocks()
        heartbeatHandler.removeCallbacks(heartbeatRunnable)
        heartbeatHandler.postDelayed(heartbeatRunnable, HEARTBEAT_INTERVAL_MS)
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        onStopRequested?.invoke()
        stopSelf()
    }

    override fun onDestroy() {
        heartbeatHandler.removeCallbacksAndMessages(null)
        if (currentInstance?.get() === this) {
            currentInstance = null
            isRunningInForeground = false
            sessionStartedAtMs = 0L
        }
        releaseLocks()
        super.onDestroy()
    }

    @Synchronized
    internal fun acquireLocks() {
        runCatching {
            val lock =
                wakeLock
                    ?: (getSystemService(POWER_SERVICE) as PowerManager)
                        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "FlashAgent::AgentTurn")
                        .apply { setReferenceCounted(false) }
                        .also { wakeLock = it }
            lock.acquire(WAKE_LOCK_TIMEOUT_MS)
        }
        runCatching {
            val wm = applicationContext.getSystemService(WIFI_SERVICE) as? WifiManager ?: return@runCatching
            val wLock =
                wifiLock
                    ?: run {
                        @Suppress("DEPRECATION")
                        val mode =
                            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                                WifiManager.WIFI_MODE_FULL_LOW_LATENCY
                            } else {
                                WifiManager.WIFI_MODE_FULL_HIGH_PERF
                            }
                        wm.createWifiLock(mode, "FlashAgent::AgentWifi")
                            .apply { setReferenceCounted(false) }
                            .also { wifiLock = it }
                    }
            if (!wLock.isHeld) wLock.acquire()
        }
    }

    @Synchronized
    private fun releaseLocks() {
        runCatching {
            if (wakeLock?.isHeld == true) wakeLock?.release()
        }
        wakeLock = null
        runCatching {
            if (wifiLock?.isHeld == true) wifiLock?.release()
        }
        wifiLock = null
    }

    companion object {
        private const val WAKE_LOCK_TIMEOUT_MS = 15 * 60 * 1000L
        private const val HEARTBEAT_INTERVAL_MS = 5 * 60 * 1000L
        private const val CHANNEL_ID = "flashagent_run"
        private const val LEGACY_DONE_CHANNEL_ID = "flashagent_done"
        private const val LEGACY_DONE_V2_CHANNEL_ID = "flashagent_done_v2"
        private const val LEGACY_APPROVAL_V2_CHANNEL_ID = "flashagent_approval_v2"
        private const val LEGACY_DONE_V3_CHANNEL_ID = "flashagent_done_v3"
        private const val LEGACY_APPROVAL_V3_CHANNEL_ID = "flashagent_approval_v3"
        private const val DONE_CHANNEL_ID = "flashagent_done_v4"
        private const val APPROVAL_CHANNEL_ID = "flashagent_approval_v4"
        private const val NOTIFICATION_ID = 7801
        private const val DONE_NOTIFICATION_ID = 7802
        private const val APPROVAL_NOTIFICATION_ID = 7803
        private const val EXTRA_TITLE = "title"
        private const val EXTRA_STATUS = "status"
        private const val ACTION_STOP_AGENT = "dev.flashagent.mobile.STOP_AGENT"
        private const val ACTION_DISMISS = "dev.flashagent.mobile.DISMISS"

        @Volatile var onStopRequested: (() -> Unit)? = null
        @Volatile var appInForeground: Boolean = true
        @Volatile var useEnglish: Boolean = resolveEnglish("auto")
        @Volatile private var isRunningInForeground: Boolean = false
        @Volatile private var sessionStartedAtMs: Long = 0L
        @Volatile private var currentInstance: java.lang.ref.WeakReference<AgentForegroundService>? = null
        @Volatile private var lastRunChannelEn: Boolean? = null
        @Volatile private var lastAlertChannelEn: Boolean? = null

        private fun ensureRunChannel(context: Context) {
            val en = useEnglish
            val nm = context.getSystemService(NOTIFICATION_SERVICE) as NotificationManager
            if (lastRunChannelEn == en && nm.getNotificationChannel(CHANNEL_ID) != null) return
            val channel =
                NotificationChannel(
                        CHANNEL_ID,
                        tr(en, "Работа агента", "Agent activity"),
                        NotificationManager.IMPORTANCE_LOW,
                    )
                    .apply {
                        description =
                            tr(
                                en,
                                "Показывает прогресс активного ответа и удерживает сессию в фоне",
                                "Shows active response progress and keeps the session alive in background",
                            )
                        setShowBadge(false)
                    }
            nm.createNotificationChannel(channel)
            lastRunChannelEn = en
        }

        private fun buildNotification(context: Context, title: String, status: String): Notification {
            val en = useEnglish
            val openIntent =
                Intent(context, MainActivity::class.java).apply {
                    flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
                }
            val openPending =
                PendingIntent.getActivity(
                    context,
                    0,
                    openIntent,
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                )
            val stopIntent = Intent(context, AgentForegroundService::class.java).setAction(ACTION_STOP_AGENT)
            val stopPending =
                PendingIntent.getService(
                    context,
                    1,
                    stopIntent,
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                )
            return NotificationCompat.Builder(context, CHANNEL_ID)
                .setSmallIcon(R.drawable.flash)
                .setContentTitle(title)
                .setContentText(status)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setSilent(true)
                .setUsesChronometer(sessionStartedAtMs > 0L)
                .setWhen(if (sessionStartedAtMs > 0L) sessionStartedAtMs else System.currentTimeMillis())
                .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
                .setContentIntent(openPending)
                .addAction(0, tr(en, "Остановить", "Stop"), stopPending)
                .build()
        }

        fun ensureAlertChannels(context: Context) {
            runCatching {
                val en = useEnglish
                val nm = context.getSystemService(NOTIFICATION_SERVICE) as NotificationManager
                listOf(
                    LEGACY_DONE_CHANNEL_ID,
                    LEGACY_DONE_V2_CHANNEL_ID,
                    LEGACY_APPROVAL_V2_CHANNEL_ID,
                    LEGACY_DONE_V3_CHANNEL_ID,
                    LEGACY_APPROVAL_V3_CHANNEL_ID,
                ).forEach { oldId ->
                    if (nm.getNotificationChannel(oldId) != null) nm.deleteNotificationChannel(oldId)
                }
                if (lastAlertChannelEn != en || nm.getNotificationChannel(DONE_CHANNEL_ID) == null) {
                    nm.createNotificationChannel(
                        NotificationChannel(
                            DONE_CHANNEL_ID,
                            tr(en, "Готовые ответы", "Completed responses"),
                            NotificationManager.IMPORTANCE_HIGH,
                        ).apply {
                            description =
                                tr(
                                    en,
                                    "Системное уведомление, когда агент завершил задачу в фоне",
                                    "System notification when the agent finishes a task in background",
                                )
                            enableVibration(true)
                            vibrationPattern = longArrayOf(0, 28)
                        }
                    )
                }
                if (lastAlertChannelEn != en || nm.getNotificationChannel(APPROVAL_CHANNEL_ID) == null) {
                    nm.createNotificationChannel(
                        NotificationChannel(
                            APPROVAL_CHANNEL_ID,
                            tr(en, "Запросы подтверждения", "Approval requests"),
                            NotificationManager.IMPORTANCE_HIGH,
                        ).apply {
                            description =
                                tr(
                                    en,
                                    "Системное уведомление, когда агент ждёт подтверждения действия",
                                    "System notification when the agent is waiting for action approval",
                                )
                            enableVibration(true)
                            vibrationPattern = longArrayOf(0, 35, 50, 35)
                        }
                    )
                }
                lastAlertChannelEn = en
            }
        }

        fun update(context: Context, title: String, status: String) {
            runCatching {
                val safeTitle = title.ifBlank { "FlashAgent" }
                val safeStatus =
                    status.ifBlank { tr(useEnglish, "Выполняю задачу…", "Running task…") }
                if (isRunningInForeground) {
                    ensureRunChannel(context)
                    val nm = context.getSystemService(NOTIFICATION_SERVICE) as NotificationManager
                    nm.notify(NOTIFICATION_ID, buildNotification(context, safeTitle, safeStatus))
                    currentInstance?.get()?.acquireLocks()
                    return@runCatching
                }
                val intent =
                    Intent(context, AgentForegroundService::class.java)
                        .putExtra(EXTRA_TITLE, safeTitle)
                        .putExtra(EXTRA_STATUS, safeStatus)
                ContextCompat.startForegroundService(context, intent)
            }
        }

        fun stop(context: Context) {
            isRunningInForeground = false
            runCatching {
                context.stopService(Intent(context, AgentForegroundService::class.java))
            }
        }

        fun notifyDone(
            context: Context,
            title: String,
            body: String,
            isApproval: Boolean = false,
            soundEnabled: Boolean = true,
        ) {
            if (appInForeground) return
            runCatching {
                ensureAlertChannels(context)
                val nm = context.getSystemService(NOTIFICATION_SERVICE) as NotificationManager
                val channelId = if (isApproval) APPROVAL_CHANNEL_ID else DONE_CHANNEL_ID
                val notifId = if (isApproval) APPROVAL_NOTIFICATION_ID else DONE_NOTIFICATION_ID
                val openIntent =
                    Intent(context, MainActivity::class.java).apply {
                        flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
                    }
                val openPending =
                    PendingIntent.getActivity(
                        context,
                        if (isApproval) 3 else 2,
                        openIntent,
                        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                    )
                val builder =
                    NotificationCompat.Builder(context, channelId)
                        .setSmallIcon(R.drawable.flash)
                        .setContentTitle(title)
                        .setContentText(body.take(140))
                        .setStyle(NotificationCompat.BigTextStyle().bigText(body.take(280)))
                        .setPriority(NotificationCompat.PRIORITY_HIGH)
                        .setAutoCancel(true)
                        .setContentIntent(openPending)
                if (!soundEnabled) {
                    builder.setSilent(true)
                }
                nm.notify(notifId, builder.build())
            }
        }

        fun clearDone(context: Context) {
            runCatching {
                val nm = context.getSystemService(NOTIFICATION_SERVICE) as NotificationManager
                nm.cancel(DONE_NOTIFICATION_ID)
                nm.cancel(APPROVAL_NOTIFICATION_ID)
            }
        }
    }
}
