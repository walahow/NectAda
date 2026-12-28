package com.nectada.net

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.Inet4Address
import java.net.InetAddress

class NetworkInfoTest {

    @Test
    fun usbTetherInterfaceNameClassificationMatchesExpectedInterfaces() {
        assertTrue(NetworkInfo.isUsbTetherInterfaceName("rndis0"))
        assertTrue(NetworkInfo.isUsbTetherInterfaceName("rndis1"))
        assertTrue(NetworkInfo.isUsbTetherInterfaceName("ncm0"))
        assertTrue(NetworkInfo.isUsbTetherInterfaceName("usb0"))
        assertTrue(NetworkInfo.isUsbTetherInterfaceName("tether0"))
        assertTrue(NetworkInfo.isUsbTetherInterfaceName("RNDIS0"))

        assertFalse(NetworkInfo.isUsbTetherInterfaceName("wlan0"))
        assertFalse(NetworkInfo.isUsbTetherInterfaceName("rmnet_data0"))
        assertFalse(NetworkInfo.isUsbTetherInterfaceName("rmnet0"))
        assertFalse(NetworkInfo.isUsbTetherInterfaceName("lo"))
        assertFalse(NetworkInfo.isUsbTetherInterfaceName("tun0"))
        assertFalse(NetworkInfo.isUsbTetherInterfaceName("ccmni0"))
        assertFalse(NetworkInfo.isUsbTetherInterfaceName("dummy0"))
        assertFalse(NetworkInfo.isUsbTetherInterfaceName("wg0"))
        assertFalse(NetworkInfo.isUsbTetherInterfaceName("p2p-wlan0-0"))
        assertFalse(NetworkInfo.isUsbTetherInterfaceName("ap0"))
        assertFalse(NetworkInfo.isUsbTetherInterfaceName("eth0"))
        assertFalse(NetworkInfo.isUsbTetherInterfaceName(""))
    }

    @Test
    fun tetherInterfaceContainsPeerSlash24() {
        val local = InetAddress.getByName("192.168.42.129") as Inet4Address
        val info = NetworkInfo.TetherInterfaceInfo(
            name = "rndis0",
            address = local,
            prefixLength = 24
        )
        assertEquals("192.168.42.129", info.ip)
        assertTrue(info.containsPeer(InetAddress.getByName("192.168.42.10")))
        assertTrue(info.containsPeer(InetAddress.getByName("192.168.42.1")))
        assertTrue(info.containsPeer(InetAddress.getByName("192.168.42.254")))

        assertFalse(info.containsPeer(InetAddress.getByName("192.168.43.10")))
        assertFalse(info.containsPeer(InetAddress.getByName("10.0.0.5")))
        assertFalse(info.containsPeer(InetAddress.getByName("127.0.0.1")))
    }

    @Test
    fun tetherInterfaceContainsPeerSlash16AndRejectsIpv6() {
        val local = InetAddress.getByName("172.16.10.1") as Inet4Address
        val info = NetworkInfo.TetherInterfaceInfo(
            name = "ncm0",
            address = local,
            prefixLength = 16
        )
        assertTrue(info.containsPeer(InetAddress.getByName("172.16.250.99")))
        assertTrue(info.containsPeer(InetAddress.getByName("172.16.0.2")))
        assertFalse(info.containsPeer(InetAddress.getByName("172.17.10.1")))
        assertFalse(info.containsPeer(InetAddress.getByName("fe80::1")))
        assertFalse(info.containsPeer(InetAddress.getByName("::1")))
    }

    @Test
    fun tetherInterfaceContainsPeerHandlesNonByteAlignedPrefix() {
        val local = InetAddress.getByName("192.168.42.17") as Inet4Address
        val info = NetworkInfo.TetherInterfaceInfo(
            name = "usb0",
            address = local,
            prefixLength = 28
        )
        assertTrue(info.containsPeer(InetAddress.getByName("192.168.42.30")))
        assertFalse(info.containsPeer(InetAddress.getByName("192.168.42.33")))
    }
}
