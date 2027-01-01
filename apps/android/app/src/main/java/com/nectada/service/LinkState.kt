package com.nectada.service

import com.nectada.BuildConfig
import com.nectada.net.CameraLens
import com.nectada.net.ClipboardKind
import com.nectada.net.DockMacroButton
import com.nectada.net.LatencyMode
import com.nectada.net.NectAdaProto
import com.nectada.net.VideoCodec
import com.nectada.net.VideoPreset
import com.nectada.net.defaultDockMacroButtons
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

enum class LinkStatus(val label: String) {
    IDLE("IDLE"),
    LISTENING("LISTENING"),
    USB_TETHER_LINK("USB TETHER"),
    ERROR("ERROR")
}

data class DockUiState(
    val speakerEnabled: Boolean = false,
    val micEnabled: Boolean = false,
    val cameraEnabled: Boolean = false,
    val torchEnabled: Boolean = false,
    val lens: CameraLens = CameraLens.FRONT,
    val mediaSource: String? = null,
    val mediaTitle: String? = null,
    val mediaArtist: String? = null,
    val mediaPlaying: Boolean = false,
    val mediaThumbnailB64: String? = null,
    val clipboardKind: ClipboardKind = ClipboardKind.EMPTY,
    val clipboardPreview: String? = null,
    val clipboardImageB64: String? = null,
    val customMacros: List<DockMacroButton> = defaultDockMacroButtons(),
    val customMacrosSynced: Boolean = false
)

data class DisplayUiState(
    val active: Boolean = false,
    val width: Int = 1920,
    val height: Int = 1080,
    val fps: Int = 60,
    val codec: VideoCodec = VideoCodec.H264,
    val bitrateBps: Int = 20_000_000,
    val rxFps: Float = 0f,
    val rxMbps: Float = 0f
)

data class LinkUiState(
    val appVersion: String = BuildConfig.VERSION_NAME,
    val peerAppVersion: String? = null,
    val versionMismatch: Boolean = false,
    val serviceRunning: Boolean = false,
    val status: LinkStatus = LinkStatus.IDLE,
    val localIp: String = "0.0.0.0",
    val usbTetherIp: String? = null,
    val controlPort: Int = NectAdaProto.CONTROL_PORT,
    val encrypted: Boolean = false,
    val pairingPin: String = "------",
    val trustedPcCount: Int = 0,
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
    val dock: DockUiState = DockUiState(),
    val display: DisplayUiState = DisplayUiState(),
    val lastImpulseProbeId: Long? = null,
    val statusDetail: String = "Ready (USB Tethering Only)"
) {
    val isLinked: Boolean
        get() = status == LinkStatus.USB_TETHER_LINK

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
