package dev.flashagent.mobile

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.coroutines.resume
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Discovers local Android Wireless Debugging ports via mDNS (NsdManager),
 * using API 34+ ServiceInfoCallback when available for reliable resolution.
 */
internal object AdbDiscovery {
    const val SERVICE_PAIRING = "_adb-tls-pairing._tcp."
    const val SERVICE_CONNECT = "_adb-tls-connect._tcp."

    private val callbackExecutor by lazy { Executors.newCachedThreadPool() }

    fun isLocalPortValid(port: Int): Boolean = port in 1..65535

    suspend fun findPort(
        context: Context,
        serviceType: String,
        timeoutMs: Long = 6_000L,
    ): Int? =
        withTimeoutOrNull(timeoutMs) {
            suspendCancellableCoroutine { cont ->
                val nsd = context.getSystemService(Context.NSD_SERVICE) as? NsdManager
                if (nsd == null) {
                    cont.resume(null)
                    return@suspendCancellableCoroutine
                }
                val finished = AtomicBoolean(false)
                var discoveryListener: NsdManager.DiscoveryListener? = null
                val infoCallbacks = mutableListOf<Any>()

                fun cleanup() {
                    discoveryListener?.let { l -> runCatching { nsd.stopServiceDiscovery(l) } }
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                        synchronized(infoCallbacks) {
                            infoCallbacks.forEach { cb ->
                                runCatching {
                                    nsd.unregisterServiceInfoCallback(cb as NsdManager.ServiceInfoCallback)
                                }
                            }
                            infoCallbacks.clear()
                        }
                    }
                }

                fun finish(port: Int?) {
                    if (!finished.compareAndSet(false, true)) return
                    cleanup()
                    if (cont.isActive) cont.resume(port)
                }

                discoveryListener =
                    object : NsdManager.DiscoveryListener {
                        override fun onDiscoveryStarted(regType: String?) {}
                        override fun onServiceFound(service: NsdServiceInfo?) {
                            if (service == null || finished.get()) return
                            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                                val cb =
                                    object : NsdManager.ServiceInfoCallback {
                                        override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) {}
                                        override fun onServiceUpdated(serviceInfo: NsdServiceInfo) {
                                            val port = serviceInfo.port
                                            if (isLocalPortValid(port)) finish(port)
                                        }
                                        override fun onServiceLost() {}
                                        override fun onServiceInfoCallbackUnregistered() {}
                                    }
                                synchronized(infoCallbacks) { infoCallbacks.add(cb) }
                                runCatching { nsd.registerServiceInfoCallback(service, callbackExecutor, cb) }
                            } else {
                                @Suppress("DEPRECATION")
                                val resolveListener =
                                    object : NsdManager.ResolveListener {
                                        override fun onResolveFailed(serviceInfo: NsdServiceInfo?, errorCode: Int) {}
                                        override fun onServiceResolved(serviceInfo: NsdServiceInfo?) {
                                            val port = serviceInfo?.port ?: 0
                                            if (isLocalPortValid(port)) finish(port)
                                        }
                                    }
                                @Suppress("DEPRECATION")
                                runCatching { nsd.resolveService(service, resolveListener) }
                            }
                        }
                        override fun onServiceLost(service: NsdServiceInfo?) {}
                        override fun onDiscoveryStopped(serviceType: String?) {}
                        override fun onStartDiscoveryFailed(serviceType: String?, errorCode: Int) {
                            finish(null)
                        }
                        override fun onStopDiscoveryFailed(serviceType: String?, errorCode: Int) {}
                    }

                cont.invokeOnCancellation {
                    finished.set(true)
                    cleanup()
                }

                runCatching {
                    nsd.discoverServices(serviceType, NsdManager.PROTOCOL_DNS_SD, discoveryListener)
                }.onFailure { finish(null) }
            }
        }

    fun watch(
        context: Context,
        serviceType: String,
        onPort: (Int?) -> Unit,
    ): () -> Unit {
        val nsd = context.getSystemService(Context.NSD_SERVICE) as? NsdManager ?: return {}
        val activeServices = linkedMapOf<String, Int>()
        val infoCallbacks = linkedMapOf<String, Any>()
        val listener =
            object : NsdManager.DiscoveryListener {
                override fun onDiscoveryStarted(regType: String?) {}
                override fun onServiceFound(service: NsdServiceInfo?) {
                    if (service == null) return
                    val serviceName = service.serviceName ?: return
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                        val cb =
                            object : NsdManager.ServiceInfoCallback {
                                override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) {}
                                override fun onServiceUpdated(serviceInfo: NsdServiceInfo) {
                                    val port = serviceInfo.port
                                    if (!isLocalPortValid(port)) return
                                    synchronized(activeServices) {
                                        activeServices[serviceName] = port
                                    }
                                    onPort(port)
                                }
                                override fun onServiceLost() {
                                    val nextPort =
                                        synchronized(activeServices) {
                                            activeServices.remove(serviceName)
                                            activeServices.values.lastOrNull()
                                        }
                                    onPort(nextPort)
                                }
                                override fun onServiceInfoCallbackUnregistered() {}
                            }
                        val old = synchronized(infoCallbacks) { infoCallbacks.put(serviceName, cb) }
                        if (old != null) {
                            runCatching {
                                nsd.unregisterServiceInfoCallback(old as NsdManager.ServiceInfoCallback)
                            }
                        }
                        runCatching { nsd.registerServiceInfoCallback(service, callbackExecutor, cb) }
                    } else {
                        @Suppress("DEPRECATION")
                        val resolveListener =
                            object : NsdManager.ResolveListener {
                                override fun onResolveFailed(serviceInfo: NsdServiceInfo?, errorCode: Int) {}
                                override fun onServiceResolved(serviceInfo: NsdServiceInfo?) {
                                    val port = serviceInfo?.port ?: 0
                                    val name = serviceInfo?.serviceName ?: return
                                    if (!isLocalPortValid(port)) return
                                    synchronized(activeServices) {
                                        activeServices[name] = port
                                    }
                                    onPort(port)
                                }
                            }
                        @Suppress("DEPRECATION")
                        runCatching { nsd.resolveService(service, resolveListener) }
                    }
                }
                override fun onServiceLost(service: NsdServiceInfo?) {
                    val name = service?.serviceName ?: return
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                        val cb = synchronized(infoCallbacks) { infoCallbacks.remove(name) }
                        if (cb != null) {
                            runCatching {
                                nsd.unregisterServiceInfoCallback(cb as NsdManager.ServiceInfoCallback)
                            }
                        }
                    }
                    val nextPort =
                        synchronized(activeServices) {
                            activeServices.remove(name)
                            activeServices.values.lastOrNull()
                        }
                    onPort(nextPort)
                }
                override fun onDiscoveryStopped(serviceType: String?) {}
                override fun onStartDiscoveryFailed(serviceType: String?, errorCode: Int) {}
                override fun onStopDiscoveryFailed(serviceType: String?, errorCode: Int) {}
            }
        runCatching { nsd.discoverServices(serviceType, NsdManager.PROTOCOL_DNS_SD, listener) }
        return {
            runCatching { nsd.stopServiceDiscovery(listener) }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                synchronized(infoCallbacks) {
                    infoCallbacks.values.forEach { cb ->
                        runCatching {
                            nsd.unregisterServiceInfoCallback(cb as NsdManager.ServiceInfoCallback)
                        }
                    }
                    infoCallbacks.clear()
                }
            }
        }
    }
}
