package com.sharedash.app.transport

import com.sharedash.app.model.TransportKind
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody

internal data class TransportEndpoint(
    val ip: String,
    val port: Int,
    val name: String,
    val kind: TransportKind,
    val deviceId: String,
    val deviceName: String,
    val osName: String,
    val link: TransferLink
)

internal enum class PostResult {
    SUCCESS,
    NOT_FOUND,
    RETRY
}

internal data class PeerProbe(val endpoint: TransportEndpoint, val advertised: List<Pair<String, Int>>)

internal fun probeEndpoint(link: TransferLink, ip: String, port: Int, expectedId: String?, localId: String): PeerProbe? {
    val request = Request.Builder().url("http://$ip:$port/api/v1/info").build()
    return try {
        link.probeClient.newCall(request).execute().use { response ->
            if (!response.isSuccessful) return null
            val info = org.json.JSONObject(response.body?.string() ?: return null)
            val id = info.optString("device_id")
            val os = info.optString("os_name")
            if (id.isBlank() || id == localId || (expectedId != null && id != expectedId) ||
                (expectedId == null && (link.kind != TransportKind.USB || os.startsWith("Android", true)))) return null
            val serverPort = info.optInt("server_port", 54321).takeIf { it in 1..65535 } ?: 54321
            val ips = info.optJSONArray("local_ips")
            val advertised = (0 until (ips?.length() ?: 0)).map { ips!!.optString(it) to serverPort }
            val name = if (link.kind == TransportKind.USB) "USB Cable" else "Wi-Fi"
            PeerProbe(TransportEndpoint(ip, port, name, link.kind, id, info.optString("device_name"), os, link), advertised)
        }
    } catch (_: java.io.IOException) { null } catch (_: org.json.JSONException) { null }
}

internal fun postChunkDetailed(
    endpoint: TransportEndpoint,
    transferId: String,
    fileName: String,
    fileSize: Long,
    chunkId: Int,
    chunkOffset: Long,
    totalChunks: Int,
    chunkBytes: ByteArray
): PostResult {
    val crc32 = java.util.zip.CRC32().apply { update(chunkBytes) }.value
    val crcHex = String.format("%08x", crc32)
    val safeFileName = fileName.filter { it.code in 32..126 && it != '"' && it != '\\' }.ifEmpty { "file.bin" }

    val request = Request.Builder()
        .url("http://${endpoint.ip}:${endpoint.port}/api/v1/transfers/chunk")
        .header("X-Transfer-Id", transferId)
        .header("X-File-Name", safeFileName)
        .header("X-File-Name-Encoded", java.net.URLEncoder.encode(fileName, "UTF-8"))
        .header("X-File-Size", fileSize.toString())
        .header("X-Chunk-Id", chunkId.toString())
        .header("X-Chunk-Offset", chunkOffset.toString())
        .header("X-Chunk-Length", chunkBytes.size.toString())
        .header("X-Chunk-Crc32", crcHex)
        .header("X-Total-Chunks", totalChunks.toString())
        .header("X-Transport", endpoint.name)
        .header("X-Transport-Kind", if (endpoint.kind == TransportKind.USB) "USB" else "WIFI")
        .post(chunkBytes.toRequestBody("application/octet-stream".toMediaType())).build()
    return try {
        endpoint.link.client.newCall(request).execute().use { response ->
            when {
                response.isSuccessful -> PostResult.SUCCESS
                response.code == 404 -> PostResult.NOT_FOUND
                else -> PostResult.RETRY
            }
        }
    } catch (_: java.io.IOException) { PostResult.RETRY }
}
