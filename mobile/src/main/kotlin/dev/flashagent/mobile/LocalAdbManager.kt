package dev.flashagent.mobile

import android.content.Context
import android.os.Build
import io.github.muntashirakon.adb.AbsAdbConnectionManager
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.math.BigInteger
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.PrivateKey
import java.security.Security
import java.security.cert.Certificate
import java.security.cert.CertificateFactory
import java.security.spec.PKCS8EncodedKeySpec
import java.util.Date
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.bouncycastle.asn1.x500.X500Name
import org.bouncycastle.cert.jcajce.JcaX509CertificateConverter
import org.bouncycastle.cert.jcajce.JcaX509v3CertificateBuilder
import org.bouncycastle.operator.jcajce.JcaContentSignerBuilder
import org.conscrypt.Conscrypt

/**
 * Native Android Wireless Debugging (ADB TLS + SPAKE2 pairing) client for `android_sh`.
 * Requires NO Linux sandbox, NO `android-tools` package, NO PC, and NO root.
 */
internal class LocalAdbManager private constructor(private val appContext: Context) :
    AbsAdbConnectionManager() {

    private val keyDir = File(appContext.filesDir, "adb")
    private val keyFile = File(keyDir, "adb_key.pk8")
    private val certFile = File(keyDir, "adb_cert.der")

    private val credLock = Any()
    @Volatile private var providerReady = false
    @Volatile private var cachedCreds: Pair<PrivateKey, Certificate>? = null

    init {
        setApi(Build.VERSION.SDK_INT)
    }

    private fun ensureInitialized(): Pair<PrivateKey, Certificate> {
        cachedCreds?.let { return it }
        return synchronized(credLock) {
            cachedCreds?.let { return it }
            if (!providerReady) {
                if (Security.getProvider("Conscrypt") == null) {
                    runCatching { Security.insertProviderAt(Conscrypt.newProvider(), 1) }
                }
                providerReady = true
            }
            loadOrGenerateCredentials().also { cachedCreds = it }
        }
    }

    private fun loadOrGenerateCredentials(): Pair<PrivateKey, Certificate> {
        if (keyFile.isFile && certFile.isFile) {
            val loaded =
                runCatching {
                    val kf = KeyFactory.getInstance("RSA")
                    val pk = kf.generatePrivate(PKCS8EncodedKeySpec(keyFile.readBytes()))
                    val cf = CertificateFactory.getInstance("X.509")
                    val c = cf.generateCertificate(ByteArrayInputStream(certFile.readBytes()))
                    pk to c
                }.getOrNull()
            if (loaded != null) return loaded
        }
        keyDir.mkdirs()
        val kpg = KeyPairGenerator.getInstance("RSA")
        kpg.initialize(2048)
        val kp = kpg.generateKeyPair()
        val now = System.currentTimeMillis()
        val issuer = X500Name("CN=FlashAgent")
        val serial = BigInteger.valueOf(now and Long.MAX_VALUE)
        val builder =
            JcaX509v3CertificateBuilder(
                issuer,
                serial,
                Date(now - 60_000L),
                Date(now + 10L * 365L * 24L * 60L * 60L * 1000L),
                issuer,
                kp.public,
            )
        val signer = JcaContentSignerBuilder("SHA256withRSA").build(kp.private)
        val generated = JcaX509CertificateConverter().getCertificate(builder.build(signer))
        keyFile.writeBytes(kp.private.encoded)
        certFile.writeBytes(generated.encoded)
        return kp.private to generated
    }

    override fun getPrivateKey(): PrivateKey = ensureInitialized().first

    override fun getCertificate(): Certificate = ensureInitialized().second

    override fun getDeviceName(): String = "FlashAgent"

    suspend fun pairDevice(host: String, port: Int, pairingCode: String): Result<Unit> =
        withContext(Dispatchers.IO) {
            runCatching {
                val en = resolveEnglish(appContext)
                ensureInitialized()
                val ok = pair(host, port, pairingCode)
                check(ok) {
                    tr(
                        en,
                        "Сопряжение отклонено. Проверь 6-значный код и порт.",
                        "Pairing rejected. Check the 6-digit code and port.",
                    )
                }
            }
        }

    suspend fun connectDevice(host: String, port: Int): Result<Unit> =
        withContext(Dispatchers.IO) {
            runCatching {
                val en = resolveEnglish(appContext)
                ensureInitialized()
                val ok = connect(host, port)
                check(ok && isConnected) {
                    tr(
                        en,
                        "Не удалось подключиться к $host:$port",
                        "Failed to connect to $host:$port",
                    )
                }
            }
        }

    suspend fun autoConnectTls(timeoutMs: Long = 6_000L): Result<Unit> =
        withContext(Dispatchers.IO) {
            runCatching {
                val en = resolveEnglish(appContext)
                ensureInitialized()
                val discoveredPort = AdbDiscovery.findPort(appContext, AdbDiscovery.SERVICE_CONNECT, timeoutMs.coerceAtMost(4_500L))
                val connectedByPort =
                    if (discoveredPort != null) {
                        runCatching { connect("127.0.0.1", discoveredPort) && isConnected }.getOrDefault(false)
                    } else false
                val ok = connectedByPort || autoConnect(appContext, timeoutMs)
                check(ok && isConnected) {
                    tr(
                        en,
                        "Сервис Wireless debugging не найден.",
                        "Wireless debugging service not found.",
                    )
                }
            }
        }

    suspend fun ensureConnected(timeoutMs: Long = 4_500L): Boolean =
        withContext(Dispatchers.IO) {
            if (isConnected) return@withContext true
            if (!hasSavedPairing(appContext)) return@withContext false
            autoConnectTls(timeoutMs).isSuccess
        }

    suspend fun disconnectDevice() =
        withContext(Dispatchers.IO) {
            runCatching { disconnect() }
        }

    private fun runShellOnce(command: String): Pair<Int, String> {
        val marker = "__FA_EXIT_" + System.nanoTime() + "__"
        val wrapped = "(\n$command\n) 2>&1; printf '\\n${marker}:%d\\n' $?"
        val stream = openStream("shell:$wrapped")
        val maxOutputBytes = 128 * 1024
        val tailLimitBytes = 512
        val headBuf = ByteArrayOutputStream()
        val tailBuf = ByteArrayOutputStream()
        var truncated = false
        val tmp = ByteArray(4096)
        stream.use { s ->
            val input = s.openInputStream()
            try {
                while (true) {
                    val n = input.read(tmp)
                    if (n < 0) break
                    if (!truncated) {
                        val room = maxOutputBytes - headBuf.size()
                        if (n <= room) {
                            headBuf.write(tmp, 0, n)
                        } else {
                            if (room > 0) headBuf.write(tmp, 0, room)
                            truncated = true
                        }
                    }
                    if (truncated) {
                        val combined = tailBuf.toByteArray()
                        tailBuf.reset()
                        val total = combined.size + n
                        if (total <= tailLimitBytes) {
                            tailBuf.write(combined)
                            tailBuf.write(tmp, 0, n)
                        } else {
                            val drop = total - tailLimitBytes
                            if (drop < combined.size) {
                                tailBuf.write(combined, drop, combined.size - drop)
                                tailBuf.write(tmp, 0, n)
                            } else {
                                val skipFromTmp = drop - combined.size
                                tailBuf.write(tmp, skipFromTmp, n - skipFromTmp)
                            }
                        }
                    }
                }
            } catch (e: java.io.IOException) {
                // libadb-android signals EOF on CLSE by throwing IOException("Stream closed.")
                if (e.message?.contains("Stream closed", ignoreCase = true) != true) {
                    throw e
                }
            }
        }
        val combinedOut =
            if (!truncated) {
                headBuf.toString(Charsets.UTF_8.name())
            } else {
                val headStr = headBuf.toString(Charsets.UTF_8.name())
                val tailStr = tailBuf.toString(Charsets.UTF_8.name())
                val markerIdx = tailStr.lastIndexOf("$marker:")
                if (markerIdx >= 0) {
                    "$headStr\n...[truncated]...\n${tailStr.substring(markerIdx)}"
                } else {
                    "$headStr\n...[truncated]...\n$tailStr"
                }
            }
        return parseAdbExitOutput(combinedOut, marker)
    }

    suspend fun execShell(command: String): Pair<Int, String> =
        withContext(Dispatchers.IO) {
            val en = resolveEnglish(appContext)
            runCatching {
                if (!isConnected) {
                    ensureConnected(4_500L)
                }
                check(isConnected) {
                    tr(en, "Wireless ADB не подключён", "Wireless ADB is not connected")
                }
                try {
                    runShellOnce(command)
                } catch (firstErr: Exception) {
                    // Wireless debugging frequently rotates ports after idle/background; reconnect once cleanly.
                    runCatching { disconnect() }
                    if (ensureConnected(4_500L)) {
                        runShellOnce(command)
                    } else {
                        throw firstErr
                    }
                }
            }.getOrElse { err -> -1 to (err.message ?: tr(en, "Ошибка ADB", "ADB error")) }
        }

    companion object {
        @Volatile private var instance: LocalAdbManager? = null

        fun get(context: Context): LocalAdbManager =
            instance
                ?: synchronized(this) {
                    instance ?: LocalAdbManager(context.applicationContext).also { instance = it }
                }

        fun isConnectedNow(): Boolean = runCatching { instance?.isConnected == true }.getOrDefault(false)

        fun hasSavedPairing(context: Context): Boolean {
            val dir = File(context.applicationContext.filesDir, "adb")
            return File(dir, "adb_key.pk8").isFile && File(dir, "adb_cert.der").isFile
        }

        internal fun parseAdbExitOutput(raw: String, marker: String): Pair<Int, String> {
            val idx = raw.lastIndexOf("$marker:")
            if (idx < 0) return -1 to raw.trimEnd()
            val after = raw.substring(idx + marker.length + 1).lineSequence().firstOrNull().orEmpty().trim()
            val code = after.toIntOrNull() ?: -1
            val body = raw.substring(0, idx).trimEnd()
            return code to body
        }
    }
}
