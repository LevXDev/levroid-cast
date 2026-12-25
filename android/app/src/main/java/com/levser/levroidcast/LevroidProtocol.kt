package com.levser.levroidcast

import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.IOException
import java.net.URI

data class TargetEndpoint(
    val host: String,
    val port: Int = 27183,
    val name: String = "Levroid PC"
)

object LevroidProtocol {
    const val DEFAULT_PORT = 27183
    const val DISCOVERY_PORT = 27184
    const val VERSION: Byte = 1

    const val KIND_VIDEO_H264: Byte = 1
    const val KIND_AUDIO_PCM: Byte = 2
    const val KIND_HEARTBEAT: Byte = 3
    const val KIND_ORIENTATION: Byte = 4

    const val FLAG_CONFIG: Byte = 0x01
    const val FLAG_KEYFRAME: Byte = 0x02

    fun writeHello(
        out: DataOutputStream,
        width: Int,
        height: Int,
        fps: Int,
        audioEnabled: Boolean,
        deviceName: String
    ) {
        val nameBytes = deviceName.toByteArray(Charsets.UTF_8)
        val nameLen = nameBytes.size.coerceAtMost(200)
        out.writeBytes("LVRD")
        out.writeByte(VERSION.toInt())
        out.writeShort(width)
        out.writeShort(height)
        out.writeByte(fps.coerceIn(15, 120))
        out.writeByte(if (audioEnabled) 1 else 0)
        out.writeByte(nameLen)
        if (nameLen > 0) {
            out.write(nameBytes, 0, nameLen)
        }
        out.flush()
    }

    fun readAck(input: DataInputStream) {
        val ack = ByteArray(6)
        input.readFully(ack)
        if (ack[0] != 'L'.code.toByte() ||
            ack[1] != 'V'.code.toByte() ||
            ack[2] != 'O'.code.toByte() ||
            ack[3] != 'K'.code.toByte() ||
            ack[4] != VERSION ||
            ack[5] != 0.toByte()
        ) {
            throw IOException("Invalid Levroid PC handshake response")
        }
    }

    @Synchronized
    fun writePacket(
        out: DataOutputStream,
        kind: Byte,
        flags: Byte,
        ptsUs: Long,
        payload: ByteArray,
        offset: Int = 0,
        length: Int = payload.size
    ) {
        out.writeByte(kind.toInt())
        out.writeByte(flags.toInt())
        out.writeLong(ptsUs)
        out.writeInt(length)
        if (length > 0) {
            out.write(payload, offset, length)
        }
    }

    fun parseQrUri(raw: String): TargetEndpoint? {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return null
        return try {
            if (trimmed.startsWith("levroid://", ignoreCase = true)) {
                val uri = URI(trimmed)
                val host = uri.host ?: return null
                val port = if (uri.port > 0) uri.port else DEFAULT_PORT
                val name = uri.rawQuery
                    ?.split('&')
                    ?.firstOrNull { it.startsWith("name=") }
                    ?.substringAfter("name=")
                    ?.replace("%20", " ")
                    ?.ifBlank { "Levroid PC" }
                    ?: "Levroid PC"
                TargetEndpoint(host, port, name)
            } else {
                val parts = trimmed.split(':')
                val host = parts[0].trim()
                if (host.isEmpty()) return null
                val port = parts.getOrNull(1)?.trim()?.toIntOrNull() ?: DEFAULT_PORT
                TargetEndpoint(host, port, host)
            }
        } catch (_: Exception) {
            null
        }
    }

    fun parseBeaconMessage(raw: String): TargetEndpoint? {
        // Format: LEVROID_HOST|<name>|<ip>|<port>|1080p|60
        val parts = raw.trim().split('|')
        if (parts.size < 4 || parts[0] != "LEVROID_HOST") return null
        val name = parts[1].ifBlank { "Levroid PC" }
        val ip = parts[2].trim()
        val port = parts[3].toIntOrNull() ?: DEFAULT_PORT
        if (ip.isEmpty()) return null
        return TargetEndpoint(ip, port, name)
    }
}
