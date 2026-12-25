package com.levser.levroidcast

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.DataOutputStream

class LevroidProtocolTest {
    @Test
    fun parsesQrUriAndManualAddress() {
        val fromQr = LevroidProtocol.parseQrUri("levroid://192.168.1.38:27183?name=Gaming%20PC&res=1080p&fps=60")
        assertNotNull(fromQr)
        assertEquals("192.168.1.38", fromQr!!.host)
        assertEquals(27183, fromQr.port)
        assertEquals("Gaming PC", fromQr.name)

        val manual = LevroidProtocol.parseQrUri("192.168.1.50:27185")
        assertNotNull(manual)
        assertEquals("192.168.1.50", manual!!.host)
        assertEquals(27185, manual.port)

        assertNull(LevroidProtocol.parseQrUri("   "))
    }

    @Test
    fun parsesUdpDiscoveryBeacon() {
        val host = LevroidProtocol.parseBeaconMessage("LEVROID_HOST|MY-PC|192.168.1.12|27183|1080p|60")
        assertNotNull(host)
        assertEquals("MY-PC", host!!.name)
        assertEquals("192.168.1.12", host.host)
        assertEquals(27183, host.port)
    }

    @Test
    fun writesExactRustCompatibleHandshake() {
        val baos = ByteArrayOutputStream()
        LevroidProtocol.writeHello(DataOutputStream(baos), 1920, 1080, 60, true, "Pixel")
        val bytes = baos.toByteArray()
        assertEquals('L'.code.toByte(), bytes[0])
        assertEquals('V'.code.toByte(), bytes[1])
        assertEquals('R'.code.toByte(), bytes[2])
        assertEquals('D'.code.toByte(), bytes[3])
        assertEquals(1.toByte(), bytes[4])
        assertEquals(60.toByte(), bytes[9])
        assertEquals(1.toByte(), bytes[10])
        assertEquals(5.toByte(), bytes[11])
    }
}
