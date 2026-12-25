package com.levser.levroidcast

import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.SocketTimeoutException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean

class LanDiscovery(private val onHostsChanged: (List<TargetEndpoint>) -> Unit) {
    private val running = AtomicBoolean(false)
    private var thread: Thread? = null
    private val hosts = ConcurrentHashMap<String, TargetEndpoint>()

    fun start() {
        if (!running.compareAndSet(false, true)) return
        thread = Thread({
            var sock: DatagramSocket? = null
            try {
                sock = DatagramSocket(LevroidProtocol.DISCOVERY_PORT).apply {
                    broadcast = true
                    soTimeout = 1000
                }
            } catch (_: Exception) {
                try {
                    sock = DatagramSocket().apply {
                        broadcast = true
                        soTimeout = 1000
                    }
                } catch (_: Exception) {
                    return@Thread
                }
            }

            val probe = "LEVROID_DISCOVER".toByteArray(Charsets.UTF_8)
            val bcast = InetAddress.getByName("255.255.255.255")
            val buf = ByteArray(256)
            var lastProbe = 0L

            while (running.get()) {
                val now = System.currentTimeMillis()
                if (now - lastProbe >= 2000L) {
                    try {
                        sock.send(DatagramPacket(probe, probe.size, bcast, LevroidProtocol.DISCOVERY_PORT))
                    } catch (_: Exception) {
                    }
                    lastProbe = now
                }
                try {
                    val pkt = DatagramPacket(buf, buf.size)
                    sock.receive(pkt)
                    val msg = String(pkt.data, 0, pkt.length, Charsets.UTF_8)
                    val host = LevroidProtocol.parseBeaconMessage(msg)
                    if (host != null) {
                        val key = "${host.host}:${host.port}"
                        if (hosts.put(key, host) != host) {
                            onHostsChanged(hosts.values.sortedBy { it.name })
                        }
                    }
                } catch (_: SocketTimeoutException) {
                } catch (_: Exception) {
                }
            }
            sock.close()
        }, "levroid-lan-discovery").apply { start() }
    }

    fun stop() {
        running.set(false)
        thread?.interrupt()
        thread = null
    }
}
