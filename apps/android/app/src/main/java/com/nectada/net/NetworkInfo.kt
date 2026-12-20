package com.nectada.net

import java.net.Inet4Address
import java.net.NetworkInterface
import java.util.Collections

object NetworkInfo {
    /**
     * Returns the best LAN IPv4 address (preferring wlan/eth interfaces over rmnet/usb/lo).
     */
    fun getLocalIpv4Address(): String {
        return try {
            val interfaces = Collections.list(NetworkInterface.getNetworkInterfaces())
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
}
