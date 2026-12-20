package com.nectada.service

import com.nectada.net.LatencyMode
import com.nectada.net.NectAdaProto
import com.nectada.net.VideoCodec
import com.nectada.net.VideoPreset
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

enum class LinkStatus(val label: String) {
    IDLE("IDLE"),
    LISTENING("LISTENING"),
    USB_LINK("USB LINK"),
    WIFI_LINK("WI-FI LINK"),
    ERROR("ERROR")
}

data class LinkUiState(
    val serviceRunning: Boolean = false,
    val status: LinkStatus = LinkStatus.IDLE,
    val localIp: String = "0.0.0.0",
    val controlPort: Int = NectAdaProto.CONTROL_PORT,
    val wifiModeEnabled: Boolean = false, // Safe default: USB ONLY (127.0.0.1, no Wi-Fi/mDNS exposure)
    val encrypted: Boolean = false,
    val pairingPin: String = "------",
    val trustedPcCount: Int = 0,
    val mdnsActive: Boolean = false,
    val hostName: String? = null,
    val speakerEnabled: Boolean = false,
    val micEnabled: Boolean = false,
    val cameraEnabled: Boolean = false,
    val speakerModeLabel: String = "AAUDIO STANDBY",
    val cameraLabel: String = "1080P30 · OFF",
    val latencyMode: LatencyMode = LatencyMode.BALANCED,
    val targetBufferMs: Float = 8.0f,
    val bufferFillMs: Float = 0.0f,
    val underruns: Long = 0L,
    val overruns: Long = 0L,
    val batteryPct: Int = 100,
    val tempC: Float = 0.0f,
    val thermalStatusLabel: String = "COOL",
    val usbVideoDedicated: Boolean = false,
    val bypassChargingHint: Boolean = false,
    val batteryOptIgnored: Boolean = true,
    val oledBlackout: Boolean = false,
    val lastImpulseProbeId: Long? = null,
    val statusDetail: String = "Ready (USB-Only Safe Mode)"
) {
    val isLinked: Boolean
        get() = status == LinkStatus.USB_LINK || status == LinkStatus.WIFI_LINK

    fun formatCameraLabel(enabled: Boolean, width: Int, height: Int, fps: Int, codec: VideoCodec, preset: VideoPreset): String {
        if (!enabled) return "${height}P$fps · OFF"
        val c = if (codec == VideoCodec.HEVC) "HEVC" else "H264"
        return "${height}P$fps · $c ${preset.label}"
    }
}

object LinkStateRepository {
    private val _state = MutableStateFlow(LinkUiState())
    val state: StateFlow<LinkUiState> = _state.asStateFlow()

    fun update(transform: (LinkUiState) -> LinkUiState) {
        _state.update(transform)
    }

    fun setOledBlackout(enabled: Boolean) {
        _state.update { it.copy(oledBlackout = enabled) }
    }
}
