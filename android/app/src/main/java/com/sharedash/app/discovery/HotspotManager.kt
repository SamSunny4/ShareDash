package com.sharedash.app.discovery

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.wifi.SupplicantState
import android.net.wifi.WifiManager
import android.net.wifi.p2p.WifiP2pConfig
import android.net.wifi.p2p.WifiP2pGroup
import android.net.wifi.p2p.WifiP2pInfo
import android.net.wifi.p2p.WifiP2pManager
import android.os.Build
import android.util.Log
import androidx.core.content.ContextCompat
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import java.util.Random
import kotlin.coroutines.resume

sealed class HotspotState {
    object Idle : HotspotState()
    object Starting : HotspotState()
    data class Active(
        val ssid: String,
        val password: String,
        val ipAddress: String = "192.168.49.1",
        val band: String = "5 GHz (Quick Share Direct)",
        val qrData: String = "WIFI:T:WPA;S:$ssid;P:$password;;"
    ) : HotspotState()
    data class Error(val message: String) : HotspotState()
}

class HotspotManager(private val context: Context) {

    private val wifiManager = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
    private val p2pManager = context.applicationContext.getSystemService(Context.WIFI_P2P_SERVICE) as? WifiP2pManager
    private var p2pChannel: WifiP2pManager.Channel? = null
    private var setupJob: Job? = null

    private val _hotspotState = MutableStateFlow<HotspotState>(HotspotState.Idle)
    val hotspotState: StateFlow<HotspotState> = _hotspotState.asStateFlow()

    init {
        try {
            p2pChannel = p2pManager?.initialize(context.applicationContext, context.mainLooper, null)
        } catch (e: Exception) {
            Log.w(TAG, "Could not initialize WifiP2pManager: ${e.message}")
        }
    }

    /**
     * Check whether device is currently connected to an active Wi-Fi AP.
     */
    fun isWifiConnected(): Boolean {
        try {
            val connectivityManager = context.applicationContext.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
            if (connectivityManager != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                return connectivityManager.allNetworks.any { network ->
                    connectivityManager.getNetworkCapabilities(network)?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
                }
            }
            @Suppress("DEPRECATION")
            val info = wifiManager?.connectionInfo
            return info != null && info.networkId != -1 && info.supplicantState == SupplicantState.COMPLETED
        } catch (e: Exception) {
            Log.w(TAG, "Error checking Wi-Fi connection state: ${e.message}")
            return false
        }
    }

    /**
     * Retrieves the connected Wi-Fi SSID, stripping quotes.
     * Returns null if not connected, or if SSID is unknown/empty.
     */
    fun getConnectedWifiSsid(): String? {
        return try {
            @Suppress("DEPRECATION")
            val info = wifiManager?.connectionInfo
            val rawSsid = info?.ssid?.replace("\"", "")?.trim()
            if (!rawSsid.isNullOrEmpty() && rawSsid != "<unknown ssid>" && rawSsid != "0x") {
                rawSsid
            } else {
                null
            }
        } catch (e: Exception) {
            null
        }
    }

    /**
     * Checks if connected to an external Wi-Fi network (i.e. not ShareDash Hotspot or Direct group).
     */
    fun isConnectedToExternalWifi(): Boolean {
        if (!isWifiConnected()) return false
        val ssid = getConnectedWifiSsid() ?: return true
        val lower = ssid.lowercase()
        // Exclude ShareDash's own Hotspot or Wi-Fi Direct groups
        if (lower.startsWith("sharedash") || lower.startsWith("direct-")) {
            return false
        }
        return true
    }

    fun hasHotspotPermission(): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            ContextCompat.checkSelfPermission(context, Manifest.permission.NEARBY_WIFI_DEVICES) == PackageManager.PERMISSION_GRANTED ||
            ContextCompat.checkSelfPermission(context, Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED
        } else {
            ContextCompat.checkSelfPermission(context, Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED
        }
    }

    @SuppressLint("MissingPermission")
    fun start5GHzHotspot(onSuccess: ((ssid: String, password: String, gateway: String) -> Unit)? = null) {
        if (_hotspotState.value == HotspotState.Starting) return
        val manager = p2pManager
        val channel = p2pChannel
        if (!hasHotspotPermission() || manager == null || channel == null) {
            _hotspotState.value = HotspotState.Error("Wi-Fi Direct is unavailable or needs permission")
            return
        }

        val previous = _hotspotState.value as? HotspotState.Active
        _hotspotState.value = HotspotState.Starting
        setupJob = CoroutineScope(Dispatchers.Main.immediate).launch {
            try {
                val active = previous?.let {
                    withTimeoutOrNull(2_000) { awaitOwnerGroup(manager, channel, it.ssid, it.password) }
                } ?: createOwnerGroup(manager, channel)
                if (active == null) {
                    removeGroup(manager, channel)
                    _hotspotState.value = HotspotState.Error("The phone could not start Wi-Fi Direct")
                } else {
                    _hotspotState.value = active
                    onSuccess?.invoke(active.ssid, active.password, active.ipAddress)
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Log.w(TAG, "Wi-Fi Direct setup failed", e)
                _hotspotState.value = HotspotState.Error("Wi-Fi Direct setup failed")
            }
        }
    }

    @SuppressLint("MissingPermission")
    private suspend fun createOwnerGroup(manager: WifiP2pManager, channel: WifiP2pManager.Channel): HotspotState.Active? {
        val prefer5GHz = com.sharedash.app.storage.SettingsManager.getInstance(context).prefer5GHz
        val bands = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && prefer5GHz) {
            listOf(true, true, false)
        } else listOf(false)
        for (use5GHz in bands) {
            removeGroup(manager, channel)
            val ssid = "DIRECT-SD-${(1000..9999).random()}"
            val password = generateRandomPassphrase(10)
            val configurable = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q
            val accepted = try {
                withTimeoutOrNull(3_000) {
                    performAction { listener ->
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                            val builder = WifiP2pConfig.Builder().setNetworkName(ssid).setPassphrase(password)
                            if (use5GHz) builder.setGroupOperatingBand(WifiP2pConfig.GROUP_OWNER_BAND_5GHZ)
                            manager.createGroup(channel, builder.build(), listener)
                        } else manager.createGroup(channel, listener)
                    }
                } == true
            } catch (e: IllegalArgumentException) {
                Log.w(TAG, "Wi-Fi Direct configuration rejected", e)
                false
            }
            if (!accepted) continue
            val active = withTimeoutOrNull(12_000) {
                awaitOwnerGroup(manager, channel, ssid.takeIf { configurable }, password.takeIf { configurable })
            }
            if (active != null) return active
        }
        return null
    }

    @SuppressLint("MissingPermission")
    private suspend fun removeGroup(manager: WifiP2pManager, channel: WifiP2pManager.Channel) {
        manager.cancelConnect(channel, null)
        withTimeoutOrNull(2_000) { performAction { manager.removeGroup(channel, it) } }
    }

    private suspend fun performAction(action: (WifiP2pManager.ActionListener) -> Unit): Boolean =
        suspendCancellableCoroutine { result ->
            action(object : WifiP2pManager.ActionListener {
                override fun onSuccess() = result.resume(true)
                override fun onFailure(reason: Int) = result.resume(false)
            })
        }

    // createGroup's success callback only acknowledges the request. Wait for the
    // matching owner group and its assigned address before advertising credentials.
    @SuppressLint("MissingPermission")
    private suspend fun awaitOwnerGroup(manager: WifiP2pManager, channel: WifiP2pManager.Channel,
                                        expectedSsid: String?, configuredPassword: String?): HotspotState.Active {
        while (true) {
            val group = suspendCancellableCoroutine<WifiP2pGroup?> { result ->
                manager.requestGroupInfo(channel) { result.resume(it) }
            }
            if (group != null && group.isGroupOwner && !group.networkName.isNullOrBlank() &&
                (expectedSsid == null || group.networkName == expectedSsid)) {
                val info = suspendCancellableCoroutine<WifiP2pInfo?> { result ->
                    manager.requestConnectionInfo(channel) { result.resume(it) }
                }
                // Android can redact groupOwnerAddress on the owner itself. The group's
                // interface identifies the right address even with USB and station Wi-Fi up.
                val address = group.`interface`?.let { name ->
                    runCatching {
                        java.net.NetworkInterface.getByName(name)?.inetAddresses?.asSequence()
                            ?.filterIsInstance<java.net.Inet4Address>()
                            ?.firstOrNull { !it.isLoopbackAddress && !it.isAnyLocalAddress && !it.isLinkLocalAddress }
                    }.getOrNull()
                } ?: (info?.groupOwnerAddress as? java.net.Inet4Address)
                val password = group.passphrase?.takeIf { it.isNotBlank() } ?: configuredPassword
                if (info?.groupFormed == true && info.isGroupOwner && address != null &&
                    !address.isAnyLocalAddress && !address.isLoopbackAddress && !password.isNullOrBlank()) {
                    val frequency = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) group.frequency else 0
                    val band = when (frequency) {
                        in 2400..2500 -> "2.4 GHz"
                        in 4900..5924 -> "5 GHz"
                        in 5925..7125 -> "6 GHz"
                        else -> "Wi-Fi Direct"
                    }
                    return HotspotState.Active(group.networkName, password, address.hostAddress!!, band)
                }
            }
            delay(350)
        }
    }

    private fun generateRandomPassphrase(length: Int = 10): String {
        val chars = "abcdefghjkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789"
        val random = Random()
        val sb = StringBuilder(length)
        for (i in 0 until length) {
            sb.append(chars[random.nextInt(chars.length)])
        }
        return sb.toString()
    }

    @SuppressLint("MissingPermission")
    fun stopHotspot() {
        setupJob?.cancel()
        val wasHosting = _hotspotState.value != HotspotState.Idle
        _hotspotState.value = HotspotState.Idle
        if (wasHosting) {
            try {
                p2pChannel?.let { p2pManager?.removeGroup(it, null) }
            } catch (e: Exception) {
                Log.w(TAG, "Could not remove Wi-Fi Direct group", e)
            }
        }
    }

    companion object {
        private const val TAG = "HotspotManager"
    }
}
