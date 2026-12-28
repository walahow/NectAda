package com.nectada.net

import java.net.Inet4Address
import java.net.InetAddress
import java.net.NetworkInterface
import java.util.Collections

object NetworkInfo {

    data class TetherInterfaceInfo(
        val name: String,
        val address: Inet4Address,
        val prefixLength: Int
    ) {
        val ip: String get() = address.hostAddress ?: ""

        fun containsPeer(peer: InetAddress): Boolean {
            if (peer !is Inet4Address || peer.isLoopbackAddress) return false
            if (prefixLength !in 1..32) return false
            val mask = -1 shl (32 - prefixLength)
            return (ipv4ToInt(address) and mask) == (ipv4ToInt(peer) and mask)
        }
    }

    /**
     * Classifies Linux/Android USB Tethering interface names (`rndis*`, `ncm*`, `usb*`, `tether*`)
     * while explicitly rejecting Wi-Fi, cellular, loopback, VPN, and hotspot interfaces.
     */
    fun isUsbTetherInterfaceName(name: String): Boolean {
        val lower = name.trim().lowercase()
        if (lower.isEmpty()) return false
        if (
            lower.startsWith("wlan") ||
            lower.startsWith("rmnet") ||
            lower.startsWith("ccmni") ||
            lower.startsWith("lo") ||
            lower.startsWith("dummy") ||
            lower.startsWith("tun") ||
            lower.startsWith("wg") ||
            lower.startsWith("p2p") ||
            lower.startsWith("ap")
        ) {
            return false
        }
        return lower.startsWith("rndis") ||
            lower.startsWith("ncm") ||
            lower.startsWith("usb") ||
            lower.startsWith("tether")
    }

    /**
     * Returns the active UP IPv4 USB Tethering interface (`rndis0`, `ncm0`, `usb0`, etc.) if present.
     */
    fun getUsbTetherInterface(): TetherInterfaceInfo? {
        return try {
            val raw = NetworkInterface.getNetworkInterfaces() ?: return null
            val interfaces = Collections.list(raw)
            for (nif in interfaces) {
                if (!nif.isUp || nif.isLoopback) continue
                if (!isUsbTetherInterfaceName(nif.name)) continue
                for (ifAddr in nif.interfaceAddresses) {
                    val addr = ifAddr.address
                    if (addr is Inet4Address && !addr.isLoopbackAddress) {
                        val rawPrefix = ifAddr.networkPrefixLength.toInt()
                        val prefix = if (rawPrefix > 0) rawPrefix.coerceIn(1, 32) else 24
                        return TetherInterfaceInfo(
                            name = nif.name,
                            address = addr,
                            prefixLength = prefix
                        )
                    }
                }
            }
            null
        } catch (_: Exception) {
            null
        }
    }

    /**
     * Returns true iff [localAddr] belongs to an active UP USB Tethering interface on this device.
     */
    fun isUsbTetherLocalAddress(localAddr: InetAddress?): Boolean {
        if (localAddr !is Inet4Address || localAddr.isLoopbackAddress) return false
        return try {
            val raw = NetworkInterface.getNetworkInterfaces() ?: return false
            val interfaces = Collections.list(raw)
            for (nif in interfaces) {
                if (!nif.isUp || nif.isLoopback) continue
                if (!isUsbTetherInterfaceName(nif.name)) continue
                for (ifAddr in nif.interfaceAddresses) {
                    val addr = ifAddr.address
                    if (addr is Inet4Address && addr == localAddr) {
                        return true
                    }
                }
            }
            false
        } catch (_: Exception) {
            false
        }
    }

    /**
     * Returns the best LAN IPv4 address (preferring wlan/eth/ap interfaces over rmnet/usb/lo).
     */
    fun getLocalIpv4Address(): String {
        return try {
            val raw = NetworkInterface.getNetworkInterfaces() ?: return "127.0.0.1"
            val interfaces = Collections.list(raw)
            var fallback: String? = null
            for (nif in interfaces) {
                if (!nif.isUp || nif.isLoopback) continue
                val name = nif.name.lowercase()
                val addrs = Collections.list(nif.inetAddresses)
                for (addr in addrs) {
                    if (addr is Inet4Address && !addr.isLoopbackAddress) {
                        val ip = addr.hostAddress ?: continue
                        if (name.startsWith("wlan") || name.startsWith("eth") || name.startsWith("ap")) {
                            return ip
                        }
                        if (fallback == null && !name.startsWith("rmnet") && !name.startsWith("ccmni")) {
                            fallback = ip
                        }
                    }
                }
            }
            fallback ?: "127.0.0.1"
        } catch (_: Exception) {
            "127.0.0.1"
        }
    }

    private fun ipv4ToInt(addr: Inet4Address): Int {
        val b = addr.address
        return ((b[0].toInt() and 0xFF) shl 24) or
            ((b[1].toInt() and 0xFF) shl 16) or
            ((b[2].toInt() and 0xFF) shl 8) or
            (b[3].toInt() and 0xFF)
    }
}
