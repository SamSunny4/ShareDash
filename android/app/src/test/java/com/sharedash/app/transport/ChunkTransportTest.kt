package com.sharedash.app.transport

import com.sharedash.app.model.TransportKind
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.MockResponse
import org.junit.Assert.*
import org.junit.Test
import java.net.Inet4Address
import java.net.InetAddress
import java.util.zip.CRC32

class ChunkTransportTest {
    private fun ip(value: String) = InetAddress.getByName(value) as Inet4Address

    @Test fun groupOwnerAcceptsItsDhcpClientAndExcludesItsOwnAddress() {
        val link = TransferLink(ip("192.168.49.1"), 26, TransportKind.WIFI_DIRECT)
        assertTrue(link.accepts(ip("192.168.49.51"), 54801))
        assertFalse(link.accepts(ip("192.168.49.1"), 54801))
        assertFalse(link.accepts(ip("192.168.49.70"), 54801))
        assertFalse(link.accepts(ip("192.168.1.3"), 54801))
        val adb = TransferLink(ip("127.0.0.1"), 8, TransportKind.USB)
        assertTrue(adb.accepts(ip("127.0.0.1"), 54325))
        assertFalse(adb.accepts(ip("127.0.0.1"), 54321))
    }

    @Test fun discoversReturnPortAndSendsChunksOnBothVerifiedSockets() {
        MockWebServer().use { server ->
            server.start(ip("127.0.0.1"), 0)
            val port = server.port
            val info = """{"device_id":"pc","os_name":"Windows","server_port":$port,"local_ips":["127.0.0.1"]}"""
            repeat(4) { server.enqueue(MockResponse().setBody(info)) }
            repeat(2) { server.enqueue(MockResponse()) }
            val usb = TransferLink(ip("127.0.0.2"), 8, TransportKind.USB)
            val wifi = TransferLink(ip("127.0.0.3"), 8, TransportKind.WIFI_DIRECT)
            val first = probeEndpoint(usb, "127.0.0.1", port, null, "phone")!!
            val (address, peerPort) = first.advertised.single()
            assertEquals(port, peerPort)
            assertNull(probeEndpoint(wifi, address, peerPort, "another-pc", "phone"))
            assertNull(probeEndpoint(wifi, address, peerPort, "pc", "pc"))
            val second = probeEndpoint(wifi, address, peerPort, first.endpoint.deviceId, "phone")!!
            val data = ByteArray(8) { it.toByte() }
            assertEquals(PostResult.SUCCESS, postChunkDetailed(second.endpoint, "batch", "test", 8, 1, 4, 2, data.copyOfRange(4, 8)))
            assertEquals(PostResult.SUCCESS, postChunkDetailed(first.endpoint, "batch", "test", 8, 0, 0, 2, data.copyOfRange(0, 4)))
            repeat(4) { assertEquals("/api/v1/info", server.takeRequest().path) }
            val received = ByteArray(data.size)
            for (kind in listOf("WIFI", "USB")) {
                val request = server.takeRequest()
                assertEquals(kind, request.getHeader("X-Transport-Kind"))
                val bytes = request.body.readByteArray()
                assertEquals("%08x".format(CRC32().apply { update(bytes) }.value), request.getHeader("X-Chunk-Crc32"))
                bytes.copyInto(received, request.getHeader("X-Chunk-Offset")!!.toInt())
            }
            assertArrayEquals(data, received)
            for (link in listOf(usb, wifi)) link.client.socketFactory.createSocket().use {
                assertEquals(link.local, it.localAddress)
            }
        }
    }
}
