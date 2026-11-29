package com.sharedash.app.server

import android.content.Context
import android.os.Build
import android.os.Environment
import android.util.Log
import com.sharedash.app.discovery.UdpDiscoveryManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.BufferedReader
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.InputStreamReader
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.ServerSocket
import java.net.Socket

class AndroidHttpServer(
    private val context: Context,
    private val port: Int = 54321,
    private val onIncomingPairRequest: (id: String, name: String, ip: String, port: Int, version: String) -> Unit = { _, _, _, _, _ -> },
    private val onPairAccepted: (targetId: String, targetName: String) -> Unit = { _, _ -> },
    private val onPairConfirmed: () -> Unit = {},
    private val onFileReceived: (fileName: String, totalBytes: Long) -> Unit = { _, _ -> }
) {
    private var serverSocket: ServerSocket? = null
    private var serverJob: Job? = null
    // A desktop may verify Direct after USB pairing. Remember the DHCP address that
    // actually reached this phone. The sender must still check its peer ID on that link.
    private val returnPaths = object : LinkedHashMap<String, Pair<String, Int>>(16, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, Pair<String, Int>>?) = size > 16
    }
    fun desktopReturnPath(id: String): Pair<String, Int>? = synchronized(returnPaths) { returnPaths[id] }

    val deviceId = com.sharedash.app.DeviceIdentity.id
    val deviceName get() = com.sharedash.app.storage.SettingsManager.getInstance(context).deviceName

    data class ActiveChunkTransfer(
        val transferId: String,
        val fileName: String,
        val totalBytes: Long,
        val totalChunks: Int,
        val targetFile: File,
        val raf: java.io.RandomAccessFile,
        val channel: java.nio.channels.FileChannel = raf.channel,
        val receivedChunks: java.util.concurrent.ConcurrentHashMap.KeySetView<Int, Boolean> = java.util.concurrent.ConcurrentHashMap.newKeySet(),
        val startTime: Long = System.currentTimeMillis(),
        val totalBytesStreamed: java.util.concurrent.atomic.AtomicLong = java.util.concurrent.atomic.AtomicLong(0L),
        var usbBytes: Long = 0,
        var linksKnown: Boolean = true,
        val chunkLocks: java.util.concurrent.ConcurrentHashMap<Int, Any> = java.util.concurrent.ConcurrentHashMap()
    )

    private val activeChunkTransfers = java.util.concurrent.ConcurrentHashMap<String, ActiveChunkTransfer>()
    // A sender may retry the last chunk after its acknowledgement was lost.
    private val completedTransfers = object : LinkedHashMap<String, Int>(128, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, Int>?): Boolean = size > 256
    }
    private val activeSockets = java.util.concurrent.ConcurrentHashMap.newKeySet<Socket>()
    private val activeFilesToCleanup = java.util.concurrent.ConcurrentHashMap.newKeySet<File>()
    private val isCancelled = java.util.concurrent.atomic.AtomicBoolean(false)
    private val cancelledTransferIds = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    private var wifiLock: android.net.wifi.WifiManager.WifiLock? = null
    private var wakeLock: android.os.PowerManager.WakeLock? = null

    fun cancelActiveTransfers() {
        isCancelled.set(true)
        Log.i(TAG, "Cancelling all active incoming transfers on Android...")

        val interrupted = synchronized(activeChunkTransfers) {
            activeChunkTransfers.keys.forEach { cancelledTransferIds.add(it) }
            activeChunkTransfers.values.toTypedArray().also { activeChunkTransfers.clear() }
        }
        interrupted.forEach { session ->
            synchronized(session) {
                if (session.receivedChunks.size != session.totalChunks) {
                    try { session.raf.close() } catch (_: Exception) {}
                    session.targetFile.delete()
                }
            }
        }

        activeFilesToCleanup.forEach { file ->
            try { file.delete() } catch (_: Exception) {}
        }
        activeFilesToCleanup.clear()

        activeSockets.forEach { sock ->
            try { sock.close() } catch (_: Exception) {}
        }
        activeSockets.clear()

        releaseHighPerfLocksIfIdle()
    }

    fun resetCancellation() {
        isCancelled.set(false)
        Log.i(TAG, "Reset server cancellation state - ready for new transfers")
    }

    private fun acquireHighPerfLocks() {
        try {
            if (wakeLock == null) {
                val powerManager = context.applicationContext.getSystemService(Context.POWER_SERVICE) as? android.os.PowerManager
                wakeLock = powerManager?.newWakeLock(
                    android.os.PowerManager.PARTIAL_WAKE_LOCK,
                    "ShareDash::HttpServerWakeLock"
                )?.apply {
                    acquire(30 * 60 * 1000L)
                }
            }
            if (wifiLock == null) {
                val wifiManager = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as? android.net.wifi.WifiManager
                val lockMode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    android.net.wifi.WifiManager.WIFI_MODE_FULL_LOW_LATENCY
                } else {
                    android.net.wifi.WifiManager.WIFI_MODE_FULL_HIGH_PERF
                }
                wifiLock = wifiManager?.createWifiLock(lockMode, "ShareDash::HttpServerWifiLock")?.apply {
                    acquire()
                }
                Log.i(TAG, "Acquired Low-Latency High-Perf WifiLock & WakeLock for high-speed reception")
            }
        } catch (e: Exception) {
            Log.w(TAG, "Failed acquiring high-perf locks: ${e.message}")
        }
    }

    private fun releaseHighPerfLocksIfIdle() {
        if (activeChunkTransfers.isEmpty()) {
            try {
                wakeLock?.let { if (it.isHeld) it.release() }
                wakeLock = null
                wifiLock?.let { if (it.isHeld) it.release() }
                wifiLock = null
                Log.i(TAG, "Released High-Perf WifiLock & WakeLock")
            } catch (e: Exception) {
                Log.w(TAG, "Error releasing high-perf locks: ${e.message}")
            }
        }
    }

    @Volatile var activePairedPeerName: String? = null
    @Volatile var pendingPairRequest: JSONObject? = null
    var onWifiConnectRequest: ((ssid: String, password: String) -> Unit)? = null
    var directHostIp: () -> String? = { null }
    var isAllowedInterface: (java.net.InetAddress) -> Boolean = { true }
    var onStartHotspotRequest: ((callback: (status: String, ssid: String, password: String, gateway: String) -> Unit) -> Unit)? = null

    fun start(scope: CoroutineScope) {
        if (serverJob != null && serverJob?.isActive == true) return

        val listener = ServerSocket()
        serverSocket = listener
        serverJob = scope.launch(Dispatchers.IO) {
            try {
                listener.reuseAddress = true
                val endpoint = InetSocketAddress("0.0.0.0", port)
                // An activity recreated during an update can briefly overlap its predecessor.
                var retryDelay = 100L
                while (isActive) {
                    try {
                        listener.bind(endpoint)
                        break
                    } catch (busy: java.net.BindException) {
                        if (retryDelay == 100L) Log.i(TAG, "Waiting for previous listener on port $port")
                        delay(retryDelay)
                        retryDelay = (retryDelay * 2).coerceAtMost(2000L)
                    }
                }
                if (!isActive) return@launch
                Log.i(TAG, "AndroidHttpServer listening on 0.0.0.0:$port")

                while (isActive) {
                    try {
                        val clientSocket = listener.accept()
                        launch(Dispatchers.IO) {
                            handleClientConnection(clientSocket)
                        }
                    } catch (e: Exception) {
                        if (!isActive || listener.isClosed) break
                    }
                }
            } catch (e: Exception) {
                if (isActive) Log.e(TAG, "Server socket error on port $port: ${e.message}")
            } finally {
                listener.close()
            }
        }
    }

    private fun handleClientConnection(socket: Socket) {
        activeSockets.add(socket)
        try {
            socket.tcpNoDelay = true
            if (!isAllowedInterface(socket.localAddress)) return
            socket.receiveBufferSize = 4 * 1024 * 1024
            socket.sendBufferSize = 1024 * 1024
            socket.soTimeout = 30000

            val input = BufferedInputStream(socket.getInputStream(), 1024 * 1024)
            val output = BufferedOutputStream(socket.getOutputStream(), 64 * 1024)
            val chunkBuffer by lazy(LazyThreadSafetyMode.NONE) { ByteArray(256 * 1024) }

            while (true) {
                // Read HTTP request line
                val firstLine = readLine(input) ?: break
                val parts = firstLine.split(" ")
                if (parts.size < 2) break

                val method = parts[0].uppercase()
                val path = parts[1]

                // Read headers
                val headers = mutableMapOf<String, String>()
                var line = readLine(input)
                while (!line.isNullOrBlank()) {
                    val colon = line.indexOf(':')
                    if (colon != -1) {
                        val key = line.substring(0, colon).trim().lowercase()
                        val value = line.substring(colon + 1).trim()
                        headers[key] = value
                    }
                    line = readLine(input)
                }

                val contentLength = headers["content-length"]?.toIntOrNull() ?: 0
                val isKeepAlive = !headers["connection"].equals("close", ignoreCase = true)

                // Route handler
                when {
                    // 1. Peer Discovery Probe: GET /api/v1/info
                    method == "GET" && path == "/api/v1/info" -> {
                        val id = headers["x-sharedash-device-id"]
                        val peerPort = headers["x-sharedash-server-port"]?.toIntOrNull()
                        val address = socket.inetAddress.hostAddress
                        if (!id.isNullOrBlank() && id.length <= 128 && peerPort != null && peerPort in 1..65535 &&
                            address != null && !socket.inetAddress.isLoopbackAddress) {
                            synchronized(returnPaths) { returnPaths[id] = address to peerPort }
                        }
                        val info = JSONObject().apply {
                            put("chunk_encodings", JSONArray().put("deflate"))
                            put("device_id", deviceId)
                            put("device_name", deviceName)
                            put("os_name", "Android " + Build.VERSION.RELEASE)
                            put("app_version", UdpDiscoveryManager.CURRENT_APP_VERSION)
                            put("server_port", port)
                            directHostIp()?.let { put("direct_host_ip", it) }
                            put("local_ips", JSONArray(getLocalIpAddresses()))
                        }
                        sendJsonResponse(output, 200, info, isKeepAlive)
                    }

                    // 2. 3-Way Handshake Step 1 (SYN): POST /api/v1/pair/request
                    method == "POST" && path == "/api/v1/pair/request" -> {
                        val bodyBytes = readExactBytes(input, contentLength)
                        val bodyStr = String(bodyBytes, Charsets.UTF_8)
                        val json = try { JSONObject(bodyStr) } catch (_: Exception) { JSONObject() }

                        val initiatorId = json.optString("initiator_device_id", "unknown")
                        val initiatorName = json.optString("initiator_name", "Remote Device")
                        val initiatorIp = socket.inetAddress.hostAddress ?: continue
                        val initiatorPort = if (socket.inetAddress.isLoopbackAddress) 54325
                            else json.optInt("initiator_port", 54321).takeIf { it in 1..65535 } ?: 54321
                        val appVer = json.optString("app_version", "0.1.0")

                        if (!UdpDiscoveryManager.isVersionCompatible(appVer)) {
                            val resp = JSONObject().apply {
                                put("success", false)
                                put("status", "VERSION_INCOMPATIBLE")
                                put("message", "Version mismatch. Minimum required version: ${UdpDiscoveryManager.MIN_SUPPORTED_APP_VERSION}")
                            }
                            sendJsonResponse(output, 400, resp, isKeepAlive)
                        } else {
                            pendingPairRequest = json.apply {
                                put("initiator_ip", initiatorIp)
                                put("initiator_port", initiatorPort)
                                put("status", "PENDING")
                                put("timestamp_ms", System.currentTimeMillis())
                            }

                            onIncomingPairRequest(initiatorId, initiatorName, initiatorIp, initiatorPort, appVer)

                            val resp = JSONObject().apply {
                                put("success", true)
                                put("status", "PENDING")
                                put("step", "SYN_RECEIVED")
                            }
                            sendJsonResponse(output, 200, resp, isKeepAlive)
                        }
                    }

                    // 3. 3-Way Handshake Step 2 (SYN-ACK): POST /api/v1/pair/respond
                    method == "POST" && path == "/api/v1/pair/respond" -> {
                        val bodyBytes = readExactBytes(input, contentLength)
                        val bodyStr = String(bodyBytes, Charsets.UTF_8)
                        val json = try { JSONObject(bodyStr) } catch (_: Exception) { JSONObject() }

                        val action = json.optString("action", "REJECT")
                        val targetName = json.optString("target_name", "Remote PC")
                        val targetId = json.optString("target_device_id", "")

                        if (action.equals("ACCEPT", ignoreCase = true)) {
                            activePairedPeerName = targetName
                            onPairAccepted(targetId, targetName)

                            val resp = JSONObject().apply {
                                put("success", true)
                                put("status", "ACCEPTED")
                                put("step", "SYN_ACK_ACCEPTED")
                            }
                            sendJsonResponse(output, 200, resp, isKeepAlive)
                        } else {
                            activePairedPeerName = null
                            pendingPairRequest = null
                            val resp = JSONObject().apply {
                                put("success", true)
                                put("status", "REJECTED")
                            }
                            sendJsonResponse(output, 200, resp, isKeepAlive)
                        }
                    }

                    // 4. 3-Way Handshake Step 3 (ACK): POST /api/v1/pair/confirm
                    method == "POST" && path == "/api/v1/pair/confirm" -> {
                        onPairConfirmed()
                        val resp = JSONObject().apply {
                            put("success", true)
                            put("status", "ESTABLISHED")
                            put("step", "ACK_CONFIRMED")
                        }
                        sendJsonResponse(output, 200, resp, isKeepAlive)
                    }

                    // 5. Pairing Status: GET /api/v1/pair/status
                    method == "GET" && path == "/api/v1/pair/status" -> {
                        val resp = JSONObject().apply {
                            put("is_paired", activePairedPeerName != null)
                            put("paired_device_name", activePairedPeerName)
                            put("pending_request", pendingPairRequest)
                        }
                        sendJsonResponse(output, 200, resp, isKeepAlive)
                    }

                    // 6. Adaptive Out-of-Order Chunk Receiver: POST /api/v1/transfers/chunk
                    method == "POST" && (path.startsWith("/api/v1/transfers/chunk") || headers.containsKey("x-chunk-id")) -> {
                        // Release the chunk lock if this link goes silent so the other
                        // link can finish its retry. Each successful read resets the timeout.
                        socket.soTimeout = 5000
                        try {
                            handleIncomingChunkUpload(input, headers, contentLength, output, chunkBuffer, isKeepAlive)
                        } catch (error: java.util.zip.DataFormatException) {
                            sendJsonResponse(output, 400, JSONObject().put("error", "INVALID_CHUNK_ENCODING"), false)
                            break
                        } catch (error: SecurityException) {
                            Log.w(TAG, "Download permission denied", error)
                            sendJsonResponse(output, 403, JSONObject().put("error", "Cannot write to Downloads/ShareDash"), false)
                            break
                        } catch (error: java.io.IOException) {
                            if (error is java.net.SocketTimeoutException || error is java.net.SocketException || error is java.io.EOFException) throw error
                            Log.w(TAG, "Could not save incoming chunk", error)
                            sendJsonResponse(output, 500, JSONObject().put("error", error.message?.take(160) ?: "File write failed"), false)
                            break
                        } finally {
                            socket.soTimeout = 30000
                        }
                    }

                    // 7. Direct File Stream Receiver: POST /api/v1/transfers/send
                    method == "POST" && path.startsWith("/api/v1/transfers/send") -> {
                        socket.soTimeout = 0
                        try {
                            handleIncomingFileUpload(input, headers, contentLength, output, isKeepAlive)
                        } finally {
                            socket.soTimeout = 30000
                        }
                    }

                    // 7b. Cancel In-Progress Transfer: POST /api/v1/transfers/cancel
                    method == "POST" && (path == "/api/v1/transfers/cancel" || path.startsWith("/api/v1/transfers/cancel")) -> {
                        activeSockets.remove(socket)
                        cancelActiveTransfers()
                        val resp = JSONObject().apply {
                            put("success", true)
                            put("message", "All active transfers cancelled")
                        }
                        sendJsonResponse(output, 200, resp, isKeepAlive)
                    }

                    // 8. Wi-Fi Hardware Capabilities: GET /api/v1/wifi_caps
                    method == "GET" && path == "/api/v1/wifi_caps" -> {
                        val wifiManager = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as? android.net.wifi.WifiManager
                        var wifiStandard = "Wi-Fi 6 (802.11ax)"
                        var maxFreqGhz = 6.0
                        var maxChannelWidthMhz = 160
                        var maxPhyRateMbps = 1200

                        try {
                            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                                val wifiInfo = wifiManager?.connectionInfo
                                if (wifiInfo != null) {
                                    when (wifiInfo.wifiStandard) {
                                        6 -> { wifiStandard = "Wi-Fi 6 (802.11ax)"; maxPhyRateMbps = 1200; maxChannelWidthMhz = 160 }
                                        7 -> { wifiStandard = "Wi-Fi 6E (802.11ax)"; maxFreqGhz = 6.0; maxPhyRateMbps = 2402; maxChannelWidthMhz = 160 }
                                        8 -> { wifiStandard = "Wi-Fi 7 (802.11be)"; maxFreqGhz = 6.0; maxPhyRateMbps = 4804; maxChannelWidthMhz = 320 }
                                        else -> {}
                                    }
                                }
                            }
                        } catch (_: Exception) {}

                        val bands = org.json.JSONArray().apply {
                            put("2.4 GHz")
                            put("5 GHz")
                            try {
                                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && wifiManager?.is6GHzBandSupported == true) {
                                    put("6 GHz")
                                }
                            } catch (_: Exception) {}
                        }

                        val resp = JSONObject().apply {
                            put("wifi_standard", wifiStandard)
                            put("max_frequency_ghz", maxFreqGhz)
                            put("max_channel_width_mhz", maxChannelWidthMhz)
                            put("max_phy_rate_mbps", maxPhyRateMbps)
                            put("supported_bands", bands)
                            put("hotspot_supported", true)
                            put("hotspot_5ghz_supported", true)
                        }
                        sendJsonResponse(output, 200, resp, isKeepAlive)
                    }

                    // 9. Wi-Fi Connect over USB: POST /api/v1/wifi_connect
                    method == "POST" && path == "/api/v1/wifi_connect" -> {
                        val bodyBytes = readExactBytes(input, contentLength)
                        val bodyStr = String(bodyBytes, Charsets.UTF_8)
                        val json = try { JSONObject(bodyStr) } catch (_: Exception) { JSONObject() }
                        val ssid = json.optString("ssid", "")
                        val password = json.optString("password", "")
                        if (ssid.isNotBlank()) {
                            onWifiConnectRequest?.invoke(ssid, password)
                            val resp = JSONObject().apply {
                                put("success", true)
                                put("status", "CONNECTING")
                                put("ssid", ssid)
                            }
                            sendJsonResponse(output, 200, resp, isKeepAlive)
                        } else {
                            val resp = JSONObject().apply {
                                put("success", false)
                                put("error", "INVALID_SSID")
                            }
                            sendJsonResponse(output, 400, resp, isKeepAlive)
                        }
                    }

                    // 10. Start Hotspot over USB: POST /api/v1/hotspot/start
                    method == "POST" && path == "/api/v1/hotspot/start" -> {
                        if (onStartHotspotRequest != null) {
                            val latch = java.util.concurrent.CountDownLatch(1)
                            var status = "timeout"
                            var resultSsid = ""
                            var resultPass = ""
                            var resultGw = "192.168.49.1"
                            try {
                                onStartHotspotRequest?.invoke { state, s, p, g ->
                                    status = state
                                    resultSsid = s
                                    resultPass = p
                                    resultGw = g
                                    latch.countDown()
                                }
                                val completed = latch.await(92, java.util.concurrent.TimeUnit.SECONDS)
                                val resp = JSONObject().apply {
                                    put("success", completed && resultSsid.isNotBlank())
                                    put("device_id", deviceId)
                                    // Older desktop clients keep USB on a timeout. The GUI offers a retry.
                                    val timedOut = !completed || status == "timeout"
                                    put("status", if (timedOut) "usb_only" else status)
                                    if (timedOut) put("timed_out", true)
                                    put("ssid", resultSsid)
                                    put("password", resultPass)
                                    put("gateway", resultGw)
                                }
                                sendJsonResponse(output, 200, resp, isKeepAlive)
                            } catch (e: Exception) {
                                val resp = JSONObject().apply {
                                    put("success", false)
                                    put("error", e.message ?: "START_HOTSPOT_ERROR")
                                }
                                sendJsonResponse(output, 500, resp, isKeepAlive)
                            }
                        } else {
                            val resp = JSONObject().apply {
                                put("success", false)
                                put("error", "HOTSPOT_HANDLER_NOT_REGISTERED")
                            }
                            sendJsonResponse(output, 500, resp, isKeepAlive)
                        }
                    }

                    // 11. CORS pre-flight OPTIONS
                    method == "OPTIONS" -> {
                        val headersStr = "HTTP/1.1 204 No Content\r\n" +
                                "Access-Control-Allow-Origin: *\r\n" +
                                "Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n" +
                                "Access-Control-Allow-Headers: *\r\n" +
                                (if (isKeepAlive) "Connection: keep-alive\r\n" else "Connection: close\r\n") +
                                "\r\n"
                        output.write(headersStr.toByteArray(Charsets.UTF_8))
                        output.flush()
                    }

                    else -> {
                        val resp = JSONObject().apply {
                            put("error", "NOT_FOUND")
                            put("path", path)
                        }
                        sendJsonResponse(output, 404, resp, isKeepAlive)
                    }
                }

                if (!isKeepAlive) break
            }
        } catch (_: java.net.SocketTimeoutException) {
            // An idle keep-alive connection or interrupted chunk timed out.
        } catch (e: Exception) {
            Log.d(TAG, "Client socket handled: ${e.message}")
        } finally {
            activeSockets.remove(socket)
            try { socket.close() } catch (_: Exception) {}
        }
    }

    var onTransferProgress: (fileName: String, bytesReceived: Long, totalBytes: Long, speedMbps: Double, usbBytes: Long?) -> Unit = { _, _, _, _, _ -> }

    private fun handleIncomingChunkUpload(
        input: BufferedInputStream,
        headers: Map<String, String>,
        contentLength: Int,
        output: BufferedOutputStream,
        buffer: ByteArray,
        isKeepAlive: Boolean = true
    ) {
        val downloadDir = File(
            Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
            "ShareDash"
        )
        if (!downloadDir.exists()) downloadDir.mkdirs()

        val chunkId = headers["x-chunk-id"]?.toIntOrNull() ?: 0
        val chunkOffset = headers["x-chunk-offset"]?.toLongOrNull() ?: 0L
        val expectedCrc32 = headers["x-chunk-crc32"]?.lowercase()?.trim() ?: ""
        val totalChunks = headers["x-total-chunks"]?.toIntOrNull() ?: 1
        val transferId = headers["x-transfer-id"] ?: "default"
        val fileSize = headers["x-file-size"]?.toLongOrNull() ?: 0L
        val encodedName = headers["x-file-name-encoded"]
        val fileName = sanitizeFileName(encodedName?.let { java.net.URLDecoder.decode(it, "UTF-8") }
            ?: headers["x-file-name"] ?: "received_file.bin")
        val sessionKey = "$transferId/$fileName"
        val encoding = headers["content-encoding"]?.lowercase() ?: "identity"
        val logicalLength = when (encoding) {
            "identity" -> contentLength
            "deflate" -> {
                val original = headers["x-chunk-length"]?.toIntOrNull() ?: 0
                if (original !in 1..MAX_DEFLATE_CHUNK || contentLength !in 1..original || expectedCrc32.length != 8)
                    throw java.util.zip.DataFormatException("Invalid compressed chunk metadata")
                original
            }
            else -> throw java.util.zip.DataFormatException("Unsupported chunk encoding")
        }
        if (contentLength < 0 || chunkId !in 0 until totalChunks || chunkOffset < 0 ||
            chunkOffset > fileSize || logicalLength > fileSize - chunkOffset) {
            sendJsonResponse(output, 400, JSONObject().put("error", "Invalid chunk bounds"), false)
            return
        }

        fun acknowledge(count: Int) {
            sendJsonResponse(output, 200, JSONObject().put("success", true).put("chunk_id", chunkId)
                .put("completed_chunks", count).put("total_chunks", totalChunks), isKeepAlive)
        }

        val session = synchronized(activeChunkTransfers) {
            if (transferId in cancelledTransferIds || sessionKey in cancelledTransferIds) {
                sendJsonResponse(output, 410, JSONObject().put("error", "TRANSFER_CANCELLED"), false)
                return
            }
            if (completedTransfers.containsKey(sessionKey)) null else activeChunkTransfers.getOrPut(sessionKey) {
                val target = reserveDownload(downloadDir, fileName)
                val raf = java.io.RandomAccessFile(target, "rw")
                acquireHighPerfLocks()
                ActiveChunkTransfer(transferId, target.name, fileSize, totalChunks, target, raf)
            }
        }
        fun readBody(write: (Int) -> Unit) {
            var remaining = contentLength
            while (remaining > 0) {
                val count = input.read(buffer, 0, minOf(remaining, buffer.size))
                if (count < 0) throw java.io.EOFException("Incomplete chunk")
                write(count)
                remaining -= count
            }
        }

        if (session == null) {
            readBody { }
            acknowledge(totalChunks)
            return
        }
        isCancelled.set(false)
        if (session.totalChunks != totalChunks || session.totalBytes != fileSize) {
            sendJsonResponse(output, 400, JSONObject().put("error", "Inconsistent file metadata"), false)
            return
        }
        // Only concurrent attempts at the same file offset need to wait for each other.
        val guard = session.chunkLocks.computeIfAbsent(chunkId) { Any() }
        synchronized(guard) {
            if (chunkId in session.receivedChunks) {
                session.chunkLocks.remove(chunkId, guard)
                readBody { }
                acknowledge(session.receivedChunks.size)
                return
            }
            val crc = java.util.zip.CRC32()
            val bytes = java.nio.ByteBuffer.wrap(buffer)
            var position = chunkOffset
            fun writeBytes(count: Int) {
                crc.update(buffer, 0, count)
                bytes.position(0)
                bytes.limit(count)
                while (bytes.hasRemaining()) {
                    val n = session.channel.write(bytes, position)
                    if (n <= 0) throw java.io.IOException("Could not write chunk")
                    position += n
                }
            }
            if (encoding == "deflate") inflateChunk(input, contentLength, logicalLength, buffer, ::writeBytes)
            else readBody(::writeBytes)
            if (expectedCrc32.isNotEmpty() && "%08x".format(crc.value) != expectedCrc32) {
                sendJsonResponse(output, 400, JSONObject().put("error", "CORRUPT_CHUNK"), isKeepAlive)
                return
            }
            val count = synchronized(session) {
                val written = session.totalBytesStreamed.get() + logicalLength
                val count = session.receivedChunks.size + 1
                if (count == totalChunks && written != fileSize) {
                    sendJsonResponse(output, 400, JSONObject().put("error", "Incomplete file"), isKeepAlive)
                    return
                }
                if (count == totalChunks) {
                    session.channel.force(true)
                    session.raf.close()
                }
                session.receivedChunks.add(chunkId)
                session.totalBytesStreamed.set(written)
                val elapsedMs = (System.currentTimeMillis() - session.startTime).coerceAtLeast(1)
                when (headers["x-transport-kind"]?.uppercase()) {
                    "USB" -> session.usbBytes += logicalLength
                    "WIFI" -> Unit
                    else -> session.linksKnown = false
                }
                onTransferProgress(session.fileName, written, fileSize, written * 8.0 / (elapsedMs * 1000.0),
                    session.usbBytes.takeIf { session.linksKnown })
                if (count == totalChunks) {
                    synchronized(activeChunkTransfers) {
                        completedTransfers[sessionKey] = count
                        activeChunkTransfers.remove(sessionKey)
                    }
                    releaseHighPerfLocksIfIdle()
                    onFileReceived(session.fileName, written)
                }
                count
            }
            session.chunkLocks.remove(chunkId, guard)
            acknowledge(count)
        }
    }

    private fun reserveDownload(directory: File, name: String): File {
        val extension = File(name).extension.let { if (it.isEmpty()) "" else ".$it" }
        val stem = name.removeSuffix(extension)
        var candidate = File(directory, name)
        var index = 1
        while (!candidate.createNewFile()) {
            candidate = File(directory, "$stem (${index++})$extension")
        }
        return candidate
    }

    private fun handleIncomingFileUpload(
        input: BufferedInputStream,
        headers: Map<String, String>,
        contentLength: Int,
        output: BufferedOutputStream,
        isKeepAlive: Boolean = true
    ) {
        if (cancelledTransferIds.contains(headers["x-file-name"] ?: "") || cancelledTransferIds.contains("all")) {
            Log.i(TAG, "Rejecting incoming file upload: transfer was cancelled.")
            val resp = JSONObject().apply {
                put("success", false)
                put("error", "TRANSFER_CANCELLED")
                put("message", "Transfer was cancelled by receiver")
            }
            sendJsonResponse(output, 410, resp, false)
            return
        }

        isCancelled.set(false)

        val downloadDir = File(
            Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
            "ShareDash"
        )
        if (!downloadDir.exists()) downloadDir.mkdirs()

        val contentType = headers["content-type"] ?: ""
        var fileName = headers["x-file-name"]?.let { sanitizeFileName(it) }
            ?: "received_file_${System.currentTimeMillis()}.bin"

        // Immediate start callback
        onTransferProgress(fileName, 0L, contentLength.toLong().coerceAtLeast(0L), 0.0, null)

        val startTime = System.currentTimeMillis()
        var lastSpeedCalcTime = startTime
        var lastSpeedCalcBytes = 0L
        var currentSmoothSpeed = 0.0
        var totalWritten = 0L

        if (contentType.contains("multipart/form-data")) {
            val boundaryMatch = Regex("boundary=(.+)").find(contentType)
            val boundary = boundaryMatch?.groupValues?.get(1)?.trim()?.removePrefix("\"")?.removeSuffix("\"") ?: ""
            val boundaryBytes = "--$boundary".toByteArray(Charsets.ISO_8859_1)

            var headerBytesConsumed = 0
            var headerLine = readLine(input)
            if (headerLine != null) headerBytesConsumed += headerLine.toByteArray(Charsets.UTF_8).size + 2
            while (!headerLine.isNullOrBlank()) {
                if (headerLine.contains("filename=\"")) {
                    val fnStart = headerLine.indexOf("filename=\"") + 10
                    val fnEnd = headerLine.indexOf("\"", fnStart)
                    if (fnEnd > fnStart) {
                        fileName = sanitizeFileName(headerLine.substring(fnStart, fnEnd))
                    }
                }
                headerLine = readLine(input)
                if (headerLine != null) headerBytesConsumed += headerLine.toByteArray(Charsets.UTF_8).size + 2
            }

            val targetFile = File(downloadDir, fileName)
            activeFilesToCleanup.add(targetFile)
            val fos = BufferedOutputStream(FileOutputStream(targetFile), 512 * 1024)

            val buf = ByteArray(512 * 1024)
            var remaining = if (contentLength > 0) (contentLength - headerBytesConsumed).toLong().coerceAtLeast(0L) else Long.MAX_VALUE
            while (remaining > 0) {
                if (isCancelled.get()) {
                    try { fos.close() } catch (_: Exception) {}
                    try { targetFile.delete() } catch (_: Exception) {}
                    activeFilesToCleanup.remove(targetFile)
                    Log.w(TAG, "Transfer cancelled during multipart stream: $fileName")
                    return
                }

                val toRead = minOf(buf.size.toLong(), remaining).toInt()
                val bytesRead = input.read(buf, 0, toRead)
                if (bytesRead == -1) break
                fos.write(buf, 0, bytesRead)
                remaining -= bytesRead
                totalWritten += bytesRead

                val now = System.currentTimeMillis()
                val totalExpected = if (contentLength > 0) contentLength.toLong() else totalWritten
                if (now - lastSpeedCalcTime >= 35L || remaining <= 0) {
                    val deltaSec = (now - lastSpeedCalcTime).coerceAtLeast(1) / 1000.0
                    val deltaBytes = totalWritten - lastSpeedCalcBytes
                    val instantSpeed = ((deltaBytes * 8.0) / 1_000_000.0) / deltaSec
                    currentSmoothSpeed = if (currentSmoothSpeed == 0.0) instantSpeed else (currentSmoothSpeed * 0.35 + instantSpeed * 0.65)
                    lastSpeedCalcTime = now
                    lastSpeedCalcBytes = totalWritten
                    onTransferProgress(fileName, totalWritten, totalExpected, currentSmoothSpeed, null)
                }
            }
            fos.flush()
            fos.close()
            activeFilesToCleanup.remove(targetFile)

            if (boundaryBytes.isNotEmpty()) {
                trimTrailingBoundary(targetFile, boundaryBytes)
            }

            checkAndMergeParts(fileName, downloadDir)
        } else {
            val targetFile = File(downloadDir, fileName)
            activeFilesToCleanup.add(targetFile)
            val fos = BufferedOutputStream(FileOutputStream(targetFile), 512 * 1024)
            val buf = ByteArray(512 * 1024)
            var remaining = if (contentLength > 0) contentLength.toLong() else Long.MAX_VALUE
            while (remaining > 0) {
                if (isCancelled.get()) {
                    try { fos.close() } catch (_: Exception) {}
                    try { targetFile.delete() } catch (_: Exception) {}
                    activeFilesToCleanup.remove(targetFile)
                    Log.w(TAG, "Transfer cancelled during stream: $fileName")
                    return
                }

                val toRead = minOf(buf.size.toLong(), remaining).toInt()
                val bytesRead = input.read(buf, 0, toRead)
                if (bytesRead == -1) break
                fos.write(buf, 0, bytesRead)
                remaining -= bytesRead
                totalWritten += bytesRead

                val now = System.currentTimeMillis()
                val totalExpected = if (contentLength > 0) contentLength.toLong() else totalWritten
                if (now - lastSpeedCalcTime >= 35L || remaining <= 0) {
                    val deltaSec = (now - lastSpeedCalcTime).coerceAtLeast(1) / 1000.0
                    val deltaBytes = totalWritten - lastSpeedCalcBytes
                    val instantSpeed = ((deltaBytes * 8.0) / 1_000_000.0) / deltaSec
                    currentSmoothSpeed = if (currentSmoothSpeed == 0.0) instantSpeed else (currentSmoothSpeed * 0.35 + instantSpeed * 0.65)
                    lastSpeedCalcTime = now
                    lastSpeedCalcBytes = totalWritten
                    onTransferProgress(fileName, totalWritten, totalExpected, currentSmoothSpeed, null)
                }
            }
            fos.flush()
            fos.close()
            activeFilesToCleanup.remove(targetFile)
            checkAndMergeParts(fileName, downloadDir)
        }

        val resp = JSONObject().apply {
            put("success", true)
            put("file_name", fileName)
            put("bytes_received", totalWritten)
            put("download_folder", downloadDir.absolutePath)
        }
        sendJsonResponse(output, 200, resp, isKeepAlive)
    }

    private fun checkAndMergeParts(partFileName: String, downloadDir: File) {
        if (!partFileName.endsWith(".part1") && !partFileName.endsWith(".part2")) {
            val file = File(downloadDir, partFileName)
            onFileReceived(partFileName, file.length())
            return
        }

        val baseName = partFileName.removeSuffix(".part1").removeSuffix(".part2")
        val part1File = File(downloadDir, "$baseName.part1")
        val part2File = File(downloadDir, "$baseName.part2")

        if (part1File.exists() && part2File.exists()) {
            val finalTarget = File(downloadDir, baseName)
            try {
                java.io.FileOutputStream(finalTarget).use { fos ->
                    val outChannel = fos.channel
                    java.io.FileInputStream(part1File).use { fis1 ->
                        fis1.channel.transferTo(0, fis1.channel.size(), outChannel)
                    }
                    java.io.FileInputStream(part2File).use { fis2 ->
                        fis2.channel.transferTo(0, fis2.channel.size(), outChannel)
                    }
                }
                part1File.delete()
                part2File.delete()
                Log.i(TAG, "Multipath merge complete: $baseName (${finalTarget.length()} bytes)")
                onFileReceived(baseName, finalTarget.length())
            } catch (e: Exception) {
                Log.e(TAG, "Failed merging multipath parts for $baseName: ${e.message}")
            }
        }
    }

    private fun findDoubleCRLF(bytes: ByteArray): Int {
        for (i in 0 until bytes.size - 3) {
            if (bytes[i] == 13.toByte() && bytes[i + 1] == 10.toByte() &&
                bytes[i + 2] == 13.toByte() && bytes[i + 3] == 10.toByte()) {
                return i
            }
        }
        return -1
    }

    private fun readLine(input: BufferedInputStream): String? {
        val baos = java.io.ByteArrayOutputStream()
        var b = input.read()
        if (b == -1) return null
        while (b != -1) {
            if (b == '\n'.code) break
            if (b != '\r'.code) baos.write(b)
            b = input.read()
        }
        return baos.toString("UTF-8")
    }

    private fun readExactBytes(input: BufferedInputStream, length: Int): ByteArray {
        val bytes = ByteArray(length)
        var offset = 0
        while (offset < length) {
            val read = input.read(bytes, offset, length - offset)
            if (read == -1) break
            offset += read
        }
        return if (offset == length) bytes else bytes.copyOf(offset)
    }

    private fun sendJsonResponse(output: BufferedOutputStream, code: Int, json: JSONObject, keepAlive: Boolean = true) {
        val body = json.toString().toByteArray(Charsets.UTF_8)
        sendRawResponse(output, code, if (code == 200) "OK" else "Error", "application/json; charset=utf-8", body, keepAlive)
    }

    private fun sendRawResponse(
        output: BufferedOutputStream,
        code: Int,
        statusText: String,
        contentType: String,
        body: ByteArray,
        keepAlive: Boolean = true
    ) {
        val connHeader = if (keepAlive) "Connection: keep-alive\r\nKeep-Alive: timeout=60, max=1000\r\n" else "Connection: close\r\n"
        val headers = "HTTP/1.1 $code $statusText\r\n" +
                "Content-Type: $contentType\r\n" +
                "Content-Length: ${body.size}\r\n" +
                "Access-Control-Allow-Origin: *\r\n" +
                "Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n" +
                "Access-Control-Allow-Headers: *\r\n" +
                connHeader + "\r\n"
        output.write(headers.toByteArray(Charsets.UTF_8))
        output.write(body)
        output.flush()
    }

    private fun getLocalIpAddresses(): List<String> {
        val list = mutableListOf<String>()
        try {
            val interfaces = NetworkInterface.getNetworkInterfaces()
            while (interfaces.hasMoreElements()) {
                val iface = interfaces.nextElement()
                if (!iface.isLoopback && iface.isUp) {
                    for (addr in iface.inetAddresses) {
                        val host = addr.hostAddress ?: ""
                        if (host.contains(".") && !host.startsWith("127.")) {
                            list.add(host)
                        }
                    }
                }
            }
        } catch (_: Exception) {}
        return list
    }

    fun stop() {
        serverJob?.cancel()
        try { serverSocket?.close() } catch (_: Exception) {}
        cancelActiveTransfers()
    }

    private fun sanitizeFileName(name: String): String {
        // Strip path separators and directory traversal
        var sanitized = name.replace("/", "_").replace("\\", "_").replace("..", "_")
        // Limit length
        if (sanitized.length > 200) {
            val ext = sanitized.substringAfterLast('.', "")
            sanitized = sanitized.take(190) + if (ext.isNotEmpty()) ".$ext" else ""
        }
        if (sanitized.isBlank()) sanitized = "received_file_${System.currentTimeMillis()}.bin"
        return sanitized
    }

    private fun trimTrailingBoundary(file: File, boundaryBytes: ByteArray) {
        // Read the last portion of the file and remove the multipart boundary
        val searchLen = boundaryBytes.size + 20 // boundary + CRLF overhead
        if (file.length() < searchLen) return

        val raf = java.io.RandomAccessFile(file, "rw")
        try {
            val tailStart = maxOf(0L, file.length() - searchLen)
            raf.seek(tailStart)
            val tail = ByteArray((file.length() - tailStart).toInt())
            raf.readFully(tail)

            // Search for the boundary pattern in the tail: \r\n--boundary
            val searchPattern = "\r\n--".toByteArray(Charsets.ISO_8859_1) + boundaryBytes.drop(2).toByteArray()
            val boundaryStr = String(boundaryBytes, Charsets.ISO_8859_1)
            val tailStr = String(tail, Charsets.ISO_8859_1)
            val idx = tailStr.lastIndexOf("\r\n$boundaryStr")
            if (idx >= 0) {
                raf.setLength(tailStart + idx)
            } else {
                // Try just the boundary without CRLF prefix
                val idx2 = tailStr.lastIndexOf(boundaryStr)
                if (idx2 >= 0) {
                    raf.setLength(tailStart + idx2)
                }
            }
        } finally {
            raf.close()
        }
    }

    companion object {
        private const val TAG = "AndroidHttpServer"
    }
}
