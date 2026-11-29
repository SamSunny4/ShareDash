package com.sharedash.app.transport

import com.sharedash.app.model.TransportKind
import okhttp3.OkHttpClient
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.Socket
import java.util.concurrent.TimeUnit
import javax.net.SocketFactory

/** A directly attached interface. Probes and uploads share its socket factory and pool. */
internal class TransferLink(
    val local: Inet4Address,
    val prefixLength: Int,
    val kind: TransportKind,
    socketFactory: SocketFactory = SourceSocketFactory(local)
) {
    val client = OkHttpClient.Builder().proxy(Proxy.NO_PROXY).socketFactory(socketFactory)
        .followRedirects(false).connectTimeout(4, TimeUnit.SECONDS)
        .readTimeout(25, TimeUnit.SECONDS).writeTimeout(25, TimeUnit.SECONDS).build()
    val probeClient = client.newBuilder().callTimeout(2, TimeUnit.SECONDS).build()

    fun accepts(ip: Inet4Address, port: Int): Boolean {
        if (port !in 1..65535) return false
        if (local.isLoopbackAddress) return ip.hostAddress == "127.0.0.1" && port == 54325
        if (ip == local || ip.isLoopbackAddress || ip.isMulticastAddress || ip.isAnyLocalAddress ||
            prefixLength !in 1..32) return false
        val mask = -1 shl (32 - prefixLength)
        fun bits(address: Inet4Address) = address.address.fold(0) { n, b -> (n shl 8) or (b.toInt() and 255) }
        return (bits(ip) and mask) == (bits(local) and mask)
    }
}

private class SourceSocketFactory(private val source: InetAddress) : SocketFactory() {
    override fun createSocket(): Socket = Socket().apply { bind(InetSocketAddress(source, 0)) }
    override fun createSocket(host: String, port: Int) = connect(InetSocketAddress(host, port))
    override fun createSocket(host: InetAddress, port: Int) = connect(InetSocketAddress(host, port))
    override fun createSocket(host: String, port: Int, local: InetAddress, localPort: Int) =
        connect(InetSocketAddress(host, port), local, localPort)
    override fun createSocket(host: InetAddress, port: Int, local: InetAddress, localPort: Int) =
        connect(InetSocketAddress(host, port), local, localPort)

    private fun connect(peer: InetSocketAddress, local: InetAddress = source, port: Int = 0): Socket {
        require(local == source)
        val socket = Socket()
        try {
            socket.bind(InetSocketAddress(source, port))
            socket.connect(peer)
            return socket
        } catch (e: Exception) {
            socket.close()
            throw e
        }
    }
}
