package com.nectada.service

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkRequest
import android.os.BatteryManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.os.Process
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.nectada.BuildConfig
import com.nectada.MainActivity
import com.nectada.R
import com.nectada.audio.AudioBridge
import com.nectada.camera.CameraStreamConfig
import com.nectada.camera.LowLatencyCamera
import com.nectada.net.AndroidTrustStore
import com.nectada.net.AuthMode
import com.nectada.net.ControlMessage
import com.nectada.net.DockAction
import com.nectada.net.HidButton
import com.nectada.net.HidEvent
import com.nectada.net.LatencyMode
import com.nectada.net.NectAdaCrypto
import com.nectada.net.NectAdaProto
import com.nectada.net.NetworkInfo
import com.nectada.net.StratagemDir
import com.nectada.net.TouchPhase
import com.nectada.net.VideoPreset
import com.nectada.net.defaultDockMacroButtons
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.IOException
import java.io.OutputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference
import java.util.concurrent.locks.ReentrantLock

typealias DisplayFrameListener = (
    annexB: ByteArray,
    length: Int,
    timestampUs: Long,
    isKeyframe: Boolean,
    isHevc: Boolean
) -> Unit

/**
 * Hardened Protocol v2 background bridge:
 * - Safe default: USB-ONLY mode (127.0.0.1 control & media, zero Wi-Fi/mDNS exposure).
 * - Optional Wi-Fi + USB mode: explicit opt-in, P-256 ECDH + 6-digit PIN / PSK mutual auth.
 * - All post-handshake Control TCP and Media UDP/TCP packets are encrypted & authenticated
 *   with AES-256-GCM + 64-packet per-stream anti-replay windows.
 * - Immediately stops Camera, Mic, Speaker, and OLED Blackout on disconnect or 6s timeout.
 */
class LinkForegroundService : Service() {

    private val running = AtomicBoolean(false)
    private val usbLock = Any()
    private val usbVideoLock = Any()
    private val controlWriteLock = Any()
    private val sessionLock = Any()
    private val cameraControlLock = Any()
    private val tetherListenerLock = Any()
    private val micActiveLock = ReentrantLock()
    private val micActiveSignal = micActiveLock.newCondition()

    private lateinit var trustStore: AndroidTrustStore

    @Volatile
    private var pairingPin: String = NectAdaCrypto.generateSixDigitPin()

    @Volatile
    private var controlSocket: Socket? = null

    @Volatile
    private var controlOut: OutputStream? = null

    @Volatile
    private var ctrlTxCipher: NectAdaCrypto.ControlCipher? = null

    @Volatile
    private var mediaCipher: NectAdaCrypto.MediaCipher? = null

    @Volatile
    private var activeClientId: String? = null

    @Volatile
    private var usbSocket: Socket? = null

    @Volatile
    private var usbOut: OutputStream? = null

    @Volatile
    private var usbVideoSocket: Socket? = null

    @Volatile
    private var usbVideoOut: BufferedOutputStream? = null

    @Volatile
    private var pcAddress: InetAddress? = null

    @Volatile
    private var pcControlIsUsbTether: Boolean = false

    @Volatile
    private var cachedUsbTether: NetworkInfo.TetherInterfaceInfo? = null

    private inner class UsbTetherListenerGroup {
        var boundIp: String? = null
        var tetherControlServer: ServerSocket? = null
        var tetherMediaServer: ServerSocket? = null
        var tetherVideoServer: ServerSocket? = null
        var controlAcceptor: Thread? = null
        var mediaAcceptor: Thread? = null
        var videoAcceptor: Thread? = null

        fun closeAllLocked() {
            runCatching { tetherControlServer?.close() }
            runCatching { tetherMediaServer?.close() }
            runCatching { tetherVideoServer?.close() }
            tetherControlServer = null
            tetherMediaServer = null
            tetherVideoServer = null
            boundIp = null
            controlAcceptor = null
            mediaAcceptor = null
            videoAcceptor = null
        }
    }

    private val tetherListeners = UsbTetherListenerGroup()

    @Volatile
    private var speakerWanted: Boolean = false

    @Volatile
    private var micWanted: Boolean = false

    @Volatile
    private var cameraWanted: Boolean = false

    @Volatile
    private var latencyMode: LatencyMode = LatencyMode.BALANCED

    @Volatile
    private var speakerGain: Float = 1.0f

    @Volatile
    private var micGain: Float = 1.0f

    @Volatile
    private var cachedMicChannels: Int = 1

    @Volatile
    private var cachedBatteryPct: Int = 100

    @Volatile
    private var cachedTempC: Float = 0f

    @Volatile
    private var cachedLocalIp: String = "127.0.0.1"

    @Volatile
    private var cachedSpeakerModeLabel: String = "AAUDIO STANDBY"

    @Volatile
    private var currentThermalStatus: Int = 0

    @Volatile
    private var cachedThermalLabel: String = "COOL"

    @Volatile
    private var cachedBypassChargingHint: Boolean = false

    private var requestedCameraPreset: VideoPreset = VideoPreset.BALANCED
    private var currentCameraConfig: CameraStreamConfig = CameraStreamConfig()

    private val micSeq = NectAdaProto.SeqCounter(1L)
    private val videoSeq = NectAdaProto.SeqCounter(1L)
    private val hidSeq = NectAdaProto.SeqCounter(1L)
    private val videoFrameId = AtomicInteger(0)

    // Pre-allocated HID encode & seal buffers owned exclusively by `hidSendExecutor`
    private val hidPayloadBuf = ByteArray(NectAdaProto.HID_PACKET_LEN)
    private val hidSealBuf = ByteArray(
        NectAdaProto.MEDIA_HEADER_LEN + NectAdaProto.HID_PACKET_LEN + NectAdaCrypto.GCM_TAG_LEN
    )
    private val pendingMoveDx = AtomicInteger(0)
    private val pendingMoveDy = AtomicInteger(0)
    private val moveFlushScheduled = AtomicBoolean(false)
    private val pendingAbsMove = AtomicLong(NO_ABS_MOVE)
    private val absMoveFlushScheduled = AtomicBoolean(false)

    // 1-second RX FPS/Mbps telemetry accumulators for DISPLAY_VIDEO (:49203)
    private val displayRxFramesWindow = AtomicInteger(0)
    private val displayRxBytesWindow = AtomicLong(0L)
    @Volatile
    private var lastDisplayTelemetryNs: Long = 0L
    @Volatile
    private var cachedDisplayRxFps: Float = 0f
    @Volatile
    private var cachedDisplayRxMbps: Float = 0f

    // Pre-allocated single-buffer USB TCP frame (`[2B u16 len][sealed packet]`) guarded by `usbLock`
    private val usbTxFrameBuf = ByteArray(2 + 65_535)
    // Pre-allocated 4-byte LE length prefix for dedicated USB video pipe (`:49203`), guarded by `usbVideoLock`
    private val usbVideoLenBuf = ByteArray(4)

    // Reusable video fragment & encryption buffers owned exclusively by the MediaCodec callback thread
    private var videoFragBuf = ByteArray(
        NectAdaProto.MEDIA_HEADER_LEN +
            NectAdaProto.VIDEO_FRAG_HEADER_LEN +
            NectAdaProto.MAX_TCP_SINGLE_VIDEO_PAYLOAD
    )
    private var videoSealBuf = ByteArray(
        NectAdaProto.MEDIA_HEADER_LEN +
            NectAdaProto.VIDEO_FRAG_HEADER_LEN +
            NectAdaProto.MAX_TCP_SINGLE_VIDEO_PAYLOAD +
            NectAdaCrypto.GCM_TAG_LEN
    )

    private var batteryReceiverRegistered = false
    private val batteryReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            updateBatteryFromIntent(intent)
        }
    }
    private var tetherReceiverRegistered = false
    private val tetherReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            Thread({ syncUsbTetherListeners() }, "NectAdaTetherSync").apply {
                isDaemon = true
                start()
            }
        }
    }
    private var connectivityManager: ConnectivityManager? = null
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private var thermalPowerManager: PowerManager? = null
    private var thermalListener: Any? = null

    private data class FailureRecord(val failures: Int, val blockedUntilMs: Long)
    private val authFailures = ConcurrentHashMap<String, FailureRecord>()

    private var wakeLock: PowerManager.WakeLock? = null

    private var micThread: Thread? = null
    private var telemetryScheduler: ScheduledExecutorService? = null
    private var dockSendExecutor: ExecutorService? = null
    private var hidSendExecutor: ExecutorService? = null
    private var camera: LowLatencyCamera? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        activeInstance.set(this)
        dockSendExecutor = Executors.newSingleThreadExecutor { r ->
            Thread(r, "nectada-dock-tx").apply { isDaemon = true }
        }
        hidSendExecutor = Executors.newSingleThreadExecutor { r ->
            Thread(r, "nectada-hid-tx").apply {
                isDaemon = true
                priority = Thread.MAX_PRIORITY - 1
            }
        }
        ensureNotificationChannel(this)
        trustStore = AndroidTrustStore(applicationContext)
        pairingPin = NectAdaCrypto.generateSixDigitPin()
        cachedUsbTether = NetworkInfo.getUsbTetherInterface()
        LinkStateRepository.update {
            it.copy(
                usbTetherIp = cachedUsbTether?.ip,
                pairingPin = pairingPin,
                trustedPcCount = trustStore.trustedCount()
            )
        }
        camera = LowLatencyCamera(
            context = applicationContext,
            onAccessUnit = { annexB, length, tsUs, isKey, isHevc ->
                sendVideoFrame(annexB, length, tsUs, isKey, isHevc)
            },
            onError = { msg ->
                Log.e(TAG, "Camera error: $msg")
                LinkStateRepository.update {
                    it.copy(
                        cameraEnabled = false,
                        cameraLabel = "1080P30 · ERR",
                        statusDetail = msg
                    )
                }
            }
        )
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> {
                stopBridge()
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_TOGGLE_BLACKOUT -> {
                val next = !LinkStateRepository.state.value.oledBlackout
                LinkStateRepository.setOledBlackout(next)
                return START_NOT_STICKY
            }
            ACTION_ROTATE_PIN -> {
                rotatePin()
                return START_NOT_STICKY
            }
            ACTION_UNPAIR_ALL -> {
                trustStore.clearAll()
                rotatePin()
                teardownActiveSession(closeControl = true)
                LinkStateRepository.update {
                    it.copy(
                        trustedPcCount = 0,
                        statusDetail = "All trusted PCs revoked; new PIN generated"
                    )
                }
                return START_NOT_STICKY
            }
        }

        promoteToForeground()
        if (running.compareAndSet(false, true)) {
            startBridge()
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        activeInstance.compareAndSet(this, null)
        stopBridge()
        unregisterTelemetryReceivers()
        dockSendExecutor?.shutdownNow()
        dockSendExecutor = null
        hidSendExecutor?.shutdownNow()
        hidSendExecutor = null
        super.onDestroy()
    }

    private fun rotatePin() {
        pairingPin = NectAdaCrypto.generateSixDigitPin()
        LinkStateRepository.update { it.copy(pairingPin = pairingPin) }
    }

    private fun promoteToForeground() {
        val notification = buildNotification("USB Tethering Bridge · Listening on :${NectAdaProto.CONTROL_PORT}")
        val fgsTypes = ServicePermissions.foregroundServiceTypes(
            context = this,
            includeMicIfGranted = true,
            includeCameraIfGranted = true
        )
        try {
            ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, fgsTypes)
        } catch (e: SecurityException) {
            Log.e(TAG, "FGS start failed with mask=$fgsTypes, falling back to mediaPlayback", e)
            val fallbackType = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
            } else {
                0
            }
            ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, fallbackType)
        }
    }

    private fun startBridge() {
        registerTelemetryReceivers()
        val localIp = cachedLocalIp
        acquireLocks()

        AudioBridge.resetStats()
        AudioBridge.setSpeakerGain(speakerGain)
        AudioBridge.setMicGain(micGain)
        // Security (C-04): Do NOT activate speaker, mic, or camera while unauthenticated/listening!
        speakerWanted = false
        micWanted = false
        cameraWanted = false
        cachedSpeakerModeLabel = "AAUDIO STANDBY"
        cachedMicChannels = 1

        val initialTarget = latencyMode.targetBufferMs(isUsb = true)
        val batteryOptIgnored = runCatching {
            val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
            pm.isIgnoringBatteryOptimizations(packageName)
        }.getOrDefault(true)
        val tetherSnapshot = cachedUsbTether
        LinkStateRepository.update {
            it.copy(
                serviceRunning = true,
                status = LinkStatus.LISTENING,
                localIp = localIp,
                usbTetherIp = tetherSnapshot?.ip,
                encrypted = false,
                pairingPin = pairingPin,
                trustedPcCount = trustStore.trustedCount(),
                speakerEnabled = false,
                micEnabled = false,
                cameraEnabled = false,
                speakerModeLabel = cachedSpeakerModeLabel,
                targetBufferMs = initialTarget,
                thermalStatusLabel = cachedThermalLabel,
                usbVideoDedicated = false,
                bypassChargingHint = cachedBypassChargingHint,
                batteryOptIgnored = batteryOptIgnored,
                statusDetail = if (tetherSnapshot != null) {
                    "USB Tether ready (${tetherSnapshot.ip}:${NectAdaProto.CONTROL_PORT})"
                } else {
                    "Enable USB Tethering in phone settings to link"
                }
            )
        }

        syncUsbTetherListeners()
        micThread = Thread(::runMicCaptureLoop, "NectAdaMicTx").apply { start() }

        telemetryScheduler = Executors.newSingleThreadScheduledExecutor { r ->
            Thread(r, "NectAdaTelemetry").apply { isDaemon = true }
        }.also { sched ->
            sched.scheduleAtFixedRate(::publishTelemetry, 500L, 500L, TimeUnit.MILLISECONDS)
        }
    }

    private fun stopBridge() {
        if (!running.getAndSet(false)) {
            releaseLocks()
            return
        }

        signalMicLoop()

        telemetryScheduler?.shutdownNow()
        telemetryScheduler = null

        unregisterTelemetryReceivers()
        teardownActiveSession(closeControl = true)

        synchronized(tetherListenerLock) {
            tetherListeners.closeAllLocked()
        }

        signalMicLoop()
        micThread?.let { t ->
            if (t !== Thread.currentThread()) {
                runCatching { t.join(350L) }
            }
        }
        micThread = null

        releaseLocks()

        cachedSpeakerModeLabel = "AAUDIO STANDBY"
        LinkStateRepository.update {
            it.copy(
                serviceRunning = false,
                status = LinkStatus.IDLE,
                encrypted = false,
                hostName = null,
                peerAppVersion = null,
                versionMismatch = false,
                speakerEnabled = false,
                micEnabled = false,
                cameraEnabled = false,
                usbVideoDedicated = false,
                oledBlackout = false,
                dock = DockUiState(
                    customMacros = defaultDockMacroButtons(),
                    customMacrosSynced = false
                ),
                display = DisplayUiState(),
                speakerModeLabel = cachedSpeakerModeLabel,
                cameraLabel = "1080P30 · OFF",
                bufferFillMs = 0f,
                statusDetail = "Stopped"
            )
        }
    }

    /**
     * Security (H-03, L-02): Immediately halt Camera, Microphone, Speaker, and OLED Blackout
     * whenever the authenticated control session closes, times out, or is revoked.
     */
    private fun teardownActiveSession(closeControl: Boolean) {
        speakerWanted = false
        micWanted = false
        synchronized(cameraControlLock) {
            cameraWanted = false
            camera?.stop()
        }
        cachedSpeakerModeLabel = "AAUDIO STANDBY"
        cachedMicChannels = 1
        signalMicLoop()

        AudioBridge.stopMic()
        AudioBridge.stopSpeaker()
        closeActiveUsb()
        pendingMoveDx.set(0)
        pendingMoveDy.set(0)
        moveFlushScheduled.set(false)
        pendingAbsMove.set(NO_ABS_MOVE)
        absMoveFlushScheduled.set(false)
        displayRxFramesWindow.set(0)
        displayRxBytesWindow.set(0L)
        lastDisplayTelemetryNs = 0L
        cachedDisplayRxFps = 0f
        cachedDisplayRxMbps = 0f

        synchronized(sessionLock) {
            mediaCipher = null
            activeClientId = null
            pcAddress = null
            pcControlIsUsbTether = false
        }

        if (closeControl) {
            closeActiveControl()
        }

        LinkStateRepository.update {
            it.copy(
                encrypted = false,
                hostName = null,
                peerAppVersion = null,
                versionMismatch = false,
                speakerEnabled = false,
                micEnabled = false,
                cameraEnabled = false,
                usbVideoDedicated = false,
                oledBlackout = false,
                dock = DockUiState(
                    customMacros = defaultDockMacroButtons(),
                    customMacrosSynced = false
                ),
                display = DisplayUiState(),
                speakerModeLabel = cachedSpeakerModeLabel,
                cameraLabel = "1080P30 · OFF"
            )
        }
    }

    private fun signalMicLoop() {
        micActiveLock.lock()
        try {
            micActiveSignal.signalAll()
        } finally {
            micActiveLock.unlock()
        }
    }

    private fun registerTelemetryReceivers() {
        // Initial snapshots before event-driven callbacks take over (0 polling during streaming)
        cachedLocalIp = NetworkInfo.getLocalIpv4Address()
        cachedUsbTether = NetworkInfo.getUsbTetherInterface()

        if (!tetherReceiverRegistered) {
            runCatching {
                val tetherFilter = IntentFilter().apply {
                    addAction(ACTION_TETHER_STATE_CHANGED)
                    addAction(ACTION_USB_STATE)
                }
                ContextCompat.registerReceiver(
                    this,
                    tetherReceiver,
                    tetherFilter,
                    ContextCompat.RECEIVER_NOT_EXPORTED
                )
                tetherReceiverRegistered = true
            }.onFailure {
                Log.w(TAG, "Failed to register USB tether BroadcastReceiver", it)
            }
        }

        if (!batteryReceiverRegistered) {
            runCatching {
                val sticky = ContextCompat.registerReceiver(
                    this,
                    batteryReceiver,
                    IntentFilter(Intent.ACTION_BATTERY_CHANGED),
                    ContextCompat.RECEIVER_NOT_EXPORTED
                )
                updateBatteryFromIntent(sticky)
                batteryReceiverRegistered = true
            }.onFailure {
                Log.w(TAG, "Failed to register battery BroadcastReceiver", it)
            }
        }

        if (networkCallback == null) {
            runCatching {
                val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
                val cb = object : ConnectivityManager.NetworkCallback() {
                    override fun onAvailable(network: Network) {
                        cachedLocalIp = NetworkInfo.getLocalIpv4Address()
                    }

                    override fun onLost(network: Network) {
                        cachedLocalIp = NetworkInfo.getLocalIpv4Address()
                    }

                    override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) {
                        cachedLocalIp = NetworkInfo.getLocalIpv4Address()
                    }
                }
                cm.registerNetworkCallback(NetworkRequest.Builder().build(), cb)
                connectivityManager = cm
                networkCallback = cb
            }.onFailure {
                Log.w(TAG, "Failed to register ConnectivityManager.NetworkCallback", it)
            }
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && thermalListener == null) {
            runCatching {
                val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
                val listener = PowerManager.OnThermalStatusChangedListener { status ->
                    handleThermalStatusChanged(status)
                }
                pm.addThermalStatusListener(listener)
                thermalPowerManager = pm
                thermalListener = listener
                handleThermalStatusChanged(pm.currentThermalStatus)
            }.onFailure {
                Log.w(TAG, "Failed to register PowerManager thermal status listener", it)
            }
        }
    }

    private fun unregisterTelemetryReceivers() {
        if (tetherReceiverRegistered) {
            runCatching { unregisterReceiver(tetherReceiver) }
            tetherReceiverRegistered = false
        }
        if (batteryReceiverRegistered) {
            runCatching { unregisterReceiver(batteryReceiver) }
            batteryReceiverRegistered = false
        }
        val cm = connectivityManager
        val cb = networkCallback
        connectivityManager = null
        networkCallback = null
        if (cm != null && cb != null) {
            runCatching { cm.unregisterNetworkCallback(cb) }
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val pm = thermalPowerManager
            val listener = thermalListener as? PowerManager.OnThermalStatusChangedListener
            thermalPowerManager = null
            thermalListener = null
            if (pm != null && listener != null) {
                runCatching { pm.removeThermalStatusListener(listener) }
            }
        }
    }

    private fun updateBatteryFromIntent(batteryIntent: Intent?) {
        if (batteryIntent == null) return
        val level = batteryIntent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
        val scale = batteryIntent.getIntExtra(BatteryManager.EXTRA_SCALE, -1)
        if (level >= 0 && scale > 0) {
            cachedBatteryPct = ((level * 100f) / scale).toInt().coerceIn(0, 100)
        }
        val tempTenths = batteryIntent.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0)
        val tempC = tempTenths / 10f
        cachedTempC = tempC

        val plugged = batteryIntent.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0)
        val pluggedUsb = (plugged and BatteryManager.BATTERY_PLUGGED_USB) != 0
        val batteryStatus = batteryIntent.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
        val isCharging = (batteryStatus == BatteryManager.BATTERY_STATUS_CHARGING)
        val bypassHint = pluggedUsb && isCharging && tempC >= 40.0f
        cachedBypassChargingHint = bypassHint

        LinkStateRepository.update {
            it.copy(
                batteryPct = cachedBatteryPct,
                tempC = if (tempC.isFinite()) tempC else 0f,
                bypassChargingHint = bypassHint
            )
        }
    }

    private fun thermalLabelForStatus(status: Int): String {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return "COOL"
        return when {
            status >= PowerManager.THERMAL_STATUS_SEVERE -> "THROTTLE"
            status == PowerManager.THERMAL_STATUS_MODERATE -> "WARM"
            else -> "COOL"
        }
    }

    private fun effectivePresetForThermal(requested: VideoPreset, status: Int): VideoPreset {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return requested
        return when {
            status >= PowerManager.THERMAL_STATUS_SEVERE -> VideoPreset.LITE
            status == PowerManager.THERMAL_STATUS_MODERATE && requested == VideoPreset.HIGH -> VideoPreset.BALANCED
            else -> requested
        }
    }

    private fun handleThermalStatusChanged(status: Int) {
        currentThermalStatus = status
        val label = thermalLabelForStatus(status)
        cachedThermalLabel = label

        var updatedCamera: CameraStreamConfig? = null
        synchronized(cameraControlLock) {
            if (cameraWanted && camera?.isRunning() == true) {
                val targetPreset = effectivePresetForThermal(requestedCameraPreset, status)
                if (currentCameraConfig.preset != targetPreset) {
                    val nextConfig = currentCameraConfig.copy(preset = targetPreset)
                    currentCameraConfig = nextConfig
                    // Fast path in LowLatencyCamera.configure() updates bitrate live without tearing down Camera2.
                    camera?.configure(nextConfig)
                    updatedCamera = nextConfig
                    Log.i(
                        TAG,
                        "Thermal auto-governor ($label): live bitrate preset -> $targetPreset (requested=$requestedCameraPreset)"
                    )
                }
            }
        }

        val camCfg = updatedCamera
        LinkStateRepository.update { state ->
            if (camCfg != null) {
                state.copy(
                    thermalStatusLabel = label,
                    cameraLabel = state.formatCameraLabel(
                        true, camCfg.width, camCfg.height, camCfg.fps, camCfg.codec, camCfg.preset
                    )
                )
            } else {
                state.copy(thermalStatusLabel = label)
            }
        }
    }

    @SuppressLint("WakelockTimeout")
    private fun acquireLocks() {
        try {
            val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
            wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "NectAda:StreamingCpu").apply {
                setReferenceCounted(false)
                acquire()
            }
        } catch (e: Exception) {
            Log.w(TAG, "Unable to acquire WakeLock", e)
        }
    }

    private fun releaseLocks() {
        runCatching {
            if (wakeLock?.isHeld == true) wakeLock?.release()
        }
        wakeLock = null
    }

    /**
     * Dynamically binds/unbinds USB Tethering TCP listeners strictly to the active USB tether
     * interface IP (`rndis*`/`ncm*`/`usb*`/`tether*`). `0.0.0.0`, `wlan0`, and `rmnet0` are NEVER bound.
     */
    private fun syncUsbTetherListeners() {
        var needsStatusRefresh = false
        synchronized(tetherListenerLock) {
            val tether = NetworkInfo.getUsbTetherInterface()
            val prevIp = cachedUsbTether?.ip
            cachedUsbTether = tether
            val currentIp = tether?.ip

            if (prevIp != currentIp) {
                LinkStateRepository.update { it.copy(usbTetherIp = currentIp) }
                needsStatusRefresh = true
            }

            if (!running.get() || tether == null) {
                if (tetherListeners.boundIp != null) {
                    tetherListeners.closeAllLocked()
                    Log.i(TAG, "USB Tether listeners closed (tether=${currentIp ?: "off"}, running=${running.get()})")
                }
                return@synchronized
            }

            val alreadyBound =
                tetherListeners.boundIp == currentIp &&
                tetherListeners.tetherControlServer?.isClosed == false &&
                tetherListeners.tetherMediaServer?.isClosed == false &&
                tetherListeners.tetherVideoServer?.isClosed == false
            if (alreadyBound) {
                return@synchronized
            }

            // Close any stale sockets (e.g., subnet IP changed or partial bind failed previously)
            tetherListeners.closeAllLocked()

            try {
                val ctrlSrv = ServerSocket().apply {
                    reuseAddress = true
                    bind(InetSocketAddress(tether.address, NectAdaProto.CONTROL_PORT))
                }
                tetherListeners.tetherControlServer = ctrlSrv
                tetherListeners.controlAcceptor = Thread(
                    { acceptLoopControl(ctrlSrv) },
                    "NectAdaTetherControl"
                ).apply {
                    isDaemon = true
                    start()
                }

                val mediaSrv = ServerSocket().apply {
                    reuseAddress = true
                    receiveBufferSize = 256 * 1024
                    bind(InetSocketAddress(tether.address, NectAdaProto.MEDIA_SPEAKER_PORT))
                }
                tetherListeners.tetherMediaServer = mediaSrv
                tetherListeners.mediaAcceptor = Thread(
                    { acceptLoopUsbMedia(mediaSrv) },
                    "NectAdaTetherMedia"
                ).apply {
                    isDaemon = true
                    priority = Thread.MAX_PRIORITY - 1
                    start()
                }

                val videoSrv = ServerSocket().apply {
                    reuseAddress = true
                    bind(InetSocketAddress(tether.address, NectAdaProto.MEDIA_VIDEO_USB_PORT))
                }
                tetherListeners.tetherVideoServer = videoSrv
                tetherListeners.videoAcceptor = Thread(
                    { acceptLoopUsbVideo(videoSrv) },
                    "NectAdaTetherVideo"
                ).apply {
                    isDaemon = true
                    start()
                }

                tetherListeners.boundIp = currentIp
                Log.i(
                    TAG,
                    "USB Tether TCP bound on ${tether.name} (${tether.ip}) " +
                        "[ctrl=:${NectAdaProto.CONTROL_PORT}, media=:${NectAdaProto.MEDIA_SPEAKER_PORT}, video=:${NectAdaProto.MEDIA_VIDEO_USB_PORT}]"
                )
            } catch (e: IOException) {
                Log.w(TAG, "Failed to bind USB Tether listeners on ${tether.ip}: ${e.message}")
                tetherListeners.closeAllLocked()
            }
        }

        if (needsStatusRefresh && running.get()) {
            refreshLinkStatus()
        }
    }

    private fun acceptLoopControl(server: ServerSocket) {
        while (running.get() && !server.isClosed) {
            val client = try {
                server.accept()
            } catch (_: IOException) {
                if (!running.get() || server.isClosed) break
                continue
            }
            // Security (C-01): NEVER kick an active session before authenticating the incoming client!
            Thread({ handleControlClient(client) }, "NectAdaControlClient").apply {
                isDaemon = true
                start()
            }
        }
    }

    private fun acceptLoopUsbMedia(server: ServerSocket) {
        while (running.get() && !server.isClosed) {
            val client = try {
                server.accept()
            } catch (_: IOException) {
                if (!running.get() || server.isClosed) break
                continue
            }
            Thread({ handleUsbMediaClient(client) }, "NectAdaUsbClient").apply {
                isDaemon = true
                priority = Thread.MAX_PRIORITY - 1
                start()
            }
        }
    }

    private fun acceptLoopUsbVideo(server: ServerSocket) {
        while (running.get() && !server.isClosed) {
            val client = try {
                server.accept()
            } catch (_: IOException) {
                if (!running.get() || server.isClosed) break
                continue
            }
            Thread({ handleUsbVideoClient(client) }, "NectAdaUsbVideoClient").apply {
                isDaemon = true
                start()
            }
        }
    }

    private fun isAuthorizedUsbDataPeer(socket: Socket): Boolean {
        val remote = socket.inetAddress ?: return false
        val (isTetherSession, expectedPc) = synchronized(sessionLock) {
            Pair(pcControlIsUsbTether, pcAddress)
        }
        if (isTetherSession && expectedPc != null && remote == expectedPc) {
            return NetworkInfo.isUsbTetherLocalAddress(socket.localAddress)
        }
        return false
    }

    private fun checkRateLimit(remoteIp: String): Boolean {
        val rec = authFailures[remoteIp] ?: return false
        val now = System.currentTimeMillis()
        if (rec.blockedUntilMs > now) {
            return true
        }
        if (rec.blockedUntilMs > 0L) {
            authFailures.remove(remoteIp)
        }
        return false
    }

    private fun recordAuthFailure(remoteIp: String) {
        val now = System.currentTimeMillis()
        val prev = authFailures[remoteIp]?.failures ?: 0
        val next = prev + 1
        if (next >= MAX_AUTH_FAILURES) {
            authFailures[remoteIp] = FailureRecord(next, now + AUTH_LOCKOUT_MS)
            // Immediately rotate the 6-digit PIN after 3 failed attempts!
            rotatePin()
            Log.w(TAG, "Auth rate-limit triggered for $remoteIp ($next failures); rotated pairing PIN")
        } else {
            authFailures[remoteIp] = FailureRecord(next, 0L)
        }
    }

    private fun handleControlClient(socket: Socket) {
        val remote = socket.inetAddress
        val remoteIp = remote.hostAddress ?: "unknown"
        var installedAsActive = false
        var installedSessionCipher: NectAdaCrypto.MediaCipher? = null

        try {
            socket.tcpNoDelay = true
            socket.soTimeout = HANDSHAKE_TIMEOUT_MS
            val out = BufferedOutputStream(socket.getOutputStream(), 4096)
            val input = BufferedInputStream(socket.getInputStream(), 4096)

            val cachedTether = cachedUsbTether
            val tether = if (cachedTether != null && socket.localAddress == cachedTether.address) {
                cachedTether
            } else {
                NetworkInfo.getUsbTetherInterface()?.also { cachedUsbTether = it }
            }
            val isFromUsbTether = tether != null &&
                socket.localAddress == tether.address &&
                tether.containsPeer(remote)

            // Strictly require USB Tethering peer (defense-in-depth)
            if (!isFromUsbTether) {
                runCatching {
                    NectAdaProto.writeControlFrame(
                        out,
                        ControlMessage.AuthError("Only Local-Only USB Tethering peers are permitted.")
                    )
                }
                return
            }

            if (checkRateLimit(remoteIp)) {
                runCatching {
                    NectAdaProto.writeControlFrame(
                        out,
                        ControlMessage.AuthError("Too many failed attempts. Wait 30s and check the new PIN on phone.")
                    )
                }
                return
            }

            // Step 1: Client MUST send AuthInit FIRST (zero pre-auth device fingerprinting — L-01!)
            val initMsg = NectAdaProto.readControlFrame(input) ?: return
            if (initMsg !is ControlMessage.AuthInit) {
                NectAdaProto.writeControlFrame(
                    out,
                    ControlMessage.AuthError("Protocol v2 authentication required (expected AuthInit).")
                )
                return
            }
            if (initMsg.protocolVersion != NectAdaProto.PROTOCOL_VERSION) {
                NectAdaProto.writeControlFrame(
                    out,
                    ControlMessage.AuthError("Protocol version mismatch (phone=v${NectAdaProto.PROTOCOL_VERSION}, pc=v${initMsg.protocolVersion}).")
                )
                return
            }
            if (initMsg.clientId.length !in 8..64) {
                NectAdaProto.writeControlFrame(out, ControlMessage.AuthError("Invalid client_id."))
                return
            }

            // Security (C-01): Reject takeover attempts while another PC is linked!
            val currentClient = activeClientId
            if (currentClient != null && currentClient != initMsg.clientId && controlSocket != null) {
                NectAdaProto.writeControlFrame(
                    out,
                    ControlMessage.AuthError("Phone is already linked to another PC. Disconnect the active session first.")
                )
                return
            }

            val clientEphPub = try {
                NectAdaCrypto.b64Decode(initMsg.clientEphPub)
            } catch (_: Exception) {
                NectAdaProto.writeControlFrame(out, ControlMessage.AuthError("Malformed client public key."))
                return
            }
            val clientNonce = try {
                NectAdaCrypto.b64Decode(initMsg.clientNonce)
            } catch (_: Exception) {
                NectAdaProto.writeControlFrame(out, ControlMessage.AuthError("Malformed client nonce."))
                return
            }
            if (clientEphPub.size != NectAdaCrypto.P256_UNCOMPRESSED_PUB_LEN ||
                clientNonce.size != NectAdaCrypto.RANDOM_NONCE_LEN
            ) {
                NectAdaProto.writeControlFrame(out, ControlMessage.AuthError("Invalid handshake key/nonce size."))
                return
            }

            // Step 2: Select PSK (trusted PC) vs 6-digit Pairing PIN
            val storedPsk = if (initMsg.hasPsk) trustStore.getPsk(initMsg.clientId) else null
            val authMode = if (storedPsk != null) AuthMode.PSK else AuthMode.PIN
            val serverKp = NectAdaCrypto.EphemeralKeyPair.generate()
            val serverNonce = NectAdaCrypto.randomBytes(NectAdaCrypto.RANDOM_NONCE_LEN)
            val deviceId = trustStore.deviceId
            val pinSnapshot = pairingPin

            NectAdaProto.writeControlFrame(
                out,
                ControlMessage.AuthChallenge(
                    protocolVersion = NectAdaProto.PROTOCOL_VERSION,
                    deviceId = deviceId,
                    serverEphPub = serverKp.publicB64,
                    serverNonce = NectAdaCrypto.b64Encode(serverNonce),
                    authMode = authMode
                )
            )

            // Step 3: Receive AuthVerify from client
            val verifyMsg = NectAdaProto.readControlFrame(input) ?: return
            if (verifyMsg !is ControlMessage.AuthVerify) {
                return
            }
            val clientProof = try {
                NectAdaCrypto.b64Decode(verifyMsg.clientProof)
            } catch (_: Exception) {
                recordAuthFailure(remoteIp)
                NectAdaProto.writeControlFrame(out, ControlMessage.AuthError("Invalid client proof encoding."))
                return
            }

            val shared = try {
                serverKp.diffieHellman(clientEphPub)
            } catch (_: Exception) {
                NectAdaProto.writeControlFrame(out, ControlMessage.AuthError("ECDH key exchange failed."))
                return
            }
            val credential = storedPsk ?: NectAdaCrypto.derivePinCredential(pinSnapshot, deviceId, serverNonce)
            val transcriptHash = NectAdaCrypto.computeTranscriptHash(
                clientId = initMsg.clientId,
                deviceId = deviceId,
                clientEphPub = clientEphPub,
                serverEphPub = serverKp.publicUncompressed,
                clientNonce = clientNonce,
                serverNonce = serverNonce
            )
            val sessionKeys = NectAdaCrypto.SessionKeys.derive(shared, credential, transcriptHash)

            if (!sessionKeys.verifyClientProof(clientProof)) {
                recordAuthFailure(remoteIp)
                NectAdaProto.writeControlFrame(
                    out,
                    ControlMessage.AuthError("Invalid pairing PIN or untrusted PC key.")
                )
                return
            }

            // Mutual auth succeeded! Clear any failure counter and persist newly paired PC PSK.
            authFailures.remove(remoteIp)
            if (authMode == AuthMode.PIN) {
                trustStore.saveTrustedPc(initMsg.clientId, initMsg.hostName, sessionKeys.nextPsk)
                rotatePin()
            }

            // Step 4: Prepare AES-256-GCM ciphers and install session state BEFORE sending AuthOk
            // so the PC's immediate :49201 (media) and :49203 (video) TCP dials never race against
            // a null/stale mediaCipher or an in-progress teardownActiveSession().
            val authOk = ControlMessage.AuthOk(
                serverProof = NectAdaCrypto.b64Encode(sessionKeys.serverProof()),
                deviceName = "${Build.MANUFACTURER} ${Build.MODEL}".trim(),
                androidApi = Build.VERSION.SDK_INT.toLong(),
                nativeSampleRate = AudioBridge.nativeSampleRate.toLong(),
                nativeBurstFrames = AudioBridge.nativeBurstFrames.toLong(),
                speakerUdpPort = NectAdaProto.MEDIA_SPEAKER_PORT,
                upstreamUdpPort = NectAdaProto.MEDIA_UPSTREAM_PORT,
                appVersion = BuildConfig.VERSION_NAME
            )

            val txCipher = NectAdaCrypto.ControlCipher(
                key = sessionKeys.ctrlS2cKey,
                sessionId = sessionKeys.sessionId,
                direction = NectAdaCrypto.DIR_SERVER_TO_CLIENT
            )
            val rxCipher = NectAdaCrypto.ControlCipher(
                key = sessionKeys.ctrlC2sKey,
                sessionId = sessionKeys.sessionId,
                direction = NectAdaCrypto.DIR_CLIENT_TO_SERVER
            )
            val newMediaCipher = NectAdaCrypto.MediaCipher.newServer(sessionKeys)

            // Tear down any stale previous session BEFORE exposing the new session to :49201/:49203.
            if (controlSocket != null || mediaCipher != null) {
                teardownActiveSession(closeControl = true)
            }

            synchronized(sessionLock) {
                mediaCipher = newMediaCipher
                activeClientId = initMsg.clientId
                pcControlIsUsbTether = true
                pcAddress = remote
            }
            installedSessionCipher = newMediaCipher

            // Atomically send plaintext AuthOk and switch this socket to encrypted control framing
            // under controlWriteLock so publishTelemetry() can never interleave before AuthOk.
            synchronized(controlWriteLock) {
                NectAdaProto.writeControlFrame(out, authOk)
                controlSocket = socket
                controlOut = out
                ctrlTxCipher = txCipher
            }
            signalMicLoop()
            installedAsActive = true

            // Heartbeat watchdog: if PC stops sending encrypted heartbeats for 6s, disconnect & stop Cam/Mic!
            socket.soTimeout = HEARTBEAT_TIMEOUT_MS
            val localVersion = normalizeAppVersion(BuildConfig.VERSION_NAME) ?: BuildConfig.VERSION_NAME
            val peerVersion = normalizeAppVersion(initMsg.appVersion)
            val hasVersionMismatch = peerVersion != null && peerVersion != localVersion
            LinkStateRepository.update {
                it.copy(
                    encrypted = true,
                    hostName = initMsg.hostName.take(48),
                    peerAppVersion = peerVersion,
                    versionMismatch = hasVersionMismatch,
                    trustedPcCount = trustStore.trustedCount()
                )
            }
            refreshLinkStatus()
            Log.i(
                TAG,
                "Authenticated AES-256-GCM session established with '${initMsg.hostName}' " +
                    "(mode=$authMode, phone=v$localVersion, pc=${peerVersion?.let { "v$it" } ?: "legacy"})"
            )

            while (running.get()) {
                val msg = NectAdaProto.readEncryptedControlFrame(input, rxCipher) ?: break
                handleControlMessage(msg)
            }
        } catch (e: IOException) {
            if (running.get() && installedAsActive) {
                Log.i(TAG, "Encrypted control session closed: ${e.message}")
            }
        } finally {
            if (installedAsActive) {
                val isCurrent = synchronized(controlWriteLock) { controlSocket === socket }
                if (isCurrent) {
                    teardownActiveSession(closeControl = true)
                    if (running.get()) {
                        refreshLinkStatus()
                    }
                } else {
                    runCatching { socket.close() }
                }
            } else {
                if (installedSessionCipher != null) {
                    val ownsCipher = synchronized(sessionLock) { mediaCipher === installedSessionCipher }
                    if (ownsCipher) {
                        teardownActiveSession(closeControl = false)
                    }
                }
                runCatching { socket.close() }
            }
        }
    }

    private fun handleControlMessage(msg: ControlMessage) {
        when (msg) {
            is ControlMessage.Welcome -> {
                LinkStateRepository.update {
                    it.copy(hostName = msg.hostName.take(48))
                }
                refreshLinkStatus()
                Log.i(TAG, "Encrypted Welcome from '${msg.hostName}'")
            }

            is ControlMessage.ConfigureAudio -> {
                speakerWanted = msg.speakerEnabled
                latencyMode = msg.latencyMode
                speakerGain = msg.speakerGain
                micGain = msg.micGain

                val isUsb = isUsbActive() || pcControlIsUsbTether
                val targetMs = latencyMode.targetBufferMs(isUsb)
                AudioBridge.setSpeakerGain(speakerGain)
                AudioBridge.setMicGain(micGain)
                AudioBridge.setTargetBufferMs(targetMs)

                val speakerActive = if (speakerWanted) {
                    AudioBridge.startSpeaker(targetMs)
                } else {
                    AudioBridge.stopSpeaker()
                    false
                }
                cachedSpeakerModeLabel = if (speakerActive) AudioBridge.speakerModeLabel else "AAUDIO STANDBY"

                val micActive = if (msg.micEnabled) {
                    if (ServicePermissions.hasMic(this)) {
                        AudioBridge.startMic(channels = 1)
                    } else {
                        Log.w(TAG, "Mic requested by PC but RECORD_AUDIO is not granted")
                        false
                    }
                } else {
                    AudioBridge.stopMic()
                    false
                }
                if (micActive) {
                    cachedMicChannels = AudioBridge.micChannels.coerceIn(1, 2)
                }
                micWanted = micActive
                signalMicLoop()

                LinkStateRepository.update {
                    it.copy(
                        speakerEnabled = speakerActive,
                        micEnabled = micActive,
                        latencyMode = latencyMode,
                        targetBufferMs = targetMs,
                        speakerModeLabel = cachedSpeakerModeLabel,
                        statusDetail = if (msg.micEnabled && !micActive) {
                            "Mic permission required on phone"
                        } else {
                            it.statusDetail
                        }
                    )
                }
            }

            is ControlMessage.ConfigureCamera -> {
                val effectivePreset = effectivePresetForThermal(msg.preset, currentThermalStatus)
                val config = CameraStreamConfig(
                    width = msg.width.toInt().coerceIn(320, 3840),
                    height = msg.height.toInt().coerceIn(240, 2160),
                    fps = msg.fps.toInt().coerceIn(15, 60),
                    preset = effectivePreset,
                    codec = msg.codec,
                    lens = msg.lens,
                    torch = msg.torch,
                    lockAeAf = msg.lockAeAf,
                    iFrameIntervalSec = if (isUsbActive() || pcControlIsUsbTether) 5 else 2
                )

                val hasCamPerm = ServicePermissions.hasCamera(this)
                synchronized(cameraControlLock) {
                    requestedCameraPreset = msg.preset
                    cameraWanted = msg.enabled
                    currentCameraConfig = config
                    if (msg.enabled && hasCamPerm) {
                        camera?.configure(config)
                    } else if (!msg.enabled) {
                        camera?.stop()
                    }
                }

                if (msg.enabled) {
                    if (hasCamPerm) {
                        LinkStateRepository.update { state ->
                            state.copy(
                                cameraEnabled = true,
                                cameraLabel = state.formatCameraLabel(
                                    true, config.width, config.height, config.fps, config.codec, config.preset
                                )
                            )
                        }
                    } else {
                        Log.w(TAG, "Camera requested by PC but CAMERA permission is not granted")
                        LinkStateRepository.update { state ->
                            state.copy(
                                cameraEnabled = false,
                                cameraLabel = "${config.height}P${config.fps} · NO PERM",
                                statusDetail = "Camera permission required on phone"
                            )
                        }
                    }
                } else {
                    LinkStateRepository.update { state ->
                        state.copy(
                            cameraEnabled = false,
                            cameraLabel = state.formatCameraLabel(
                                false, config.width, config.height, config.fps, config.codec, config.preset
                            )
                        )
                    }
                }
            }

            ControlMessage.RequestKeyframe -> {
                camera?.requestKeyframe()
            }

            is ControlMessage.ConfigureDisplay -> {
                if (!msg.enabled) {
                    displayRxFramesWindow.set(0)
                    displayRxBytesWindow.set(0L)
                    lastDisplayTelemetryNs = 0L
                    cachedDisplayRxFps = 0f
                    cachedDisplayRxMbps = 0f
                }
                LinkStateRepository.update {
                    it.copy(
                        display = it.display.copy(
                            active = msg.enabled,
                            width = msg.width,
                            height = msg.height,
                            fps = msg.fps,
                            codec = msg.codec,
                            bitrateBps = msg.bitrateBps,
                            rxFps = if (msg.enabled) it.display.rxFps else 0f,
                            rxMbps = if (msg.enabled) it.display.rxMbps else 0f
                        )
                    )
                }
            }

            is ControlMessage.SetOledBlackout -> {
                LinkStateRepository.setOledBlackout(msg.enabled)
                pushDockModeTelemetryNow()
            }

            is ControlMessage.DockState -> {
                LinkStateRepository.update { state ->
                    state.copy(
                        dock = state.dock.copy(
                            speakerEnabled = msg.speakerEnabled,
                            micEnabled = msg.micEnabled,
                            cameraEnabled = msg.cameraEnabled,
                            torchEnabled = msg.torchEnabled,
                            lens = msg.lens,
                            mediaSource = msg.mediaSource,
                            mediaTitle = msg.mediaTitle,
                            mediaArtist = msg.mediaArtist,
                            mediaPlaying = msg.mediaPlaying,
                            mediaThumbnailB64 = msg.mediaThumbnailB64,
                            clipboardKind = msg.clipboardKind,
                            clipboardPreview = msg.clipboardPreview,
                            clipboardImageB64 = msg.clipboardImageB64
                        )
                    )
                }
            }

            is ControlMessage.SyncDockMacros -> {
                val clamped = msg.macros.take(NectAdaProto.MAX_CUSTOM_DOCK_MACROS)
                LinkStateRepository.update { state ->
                    state.copy(
                        dock = state.dock.copy(
                            customMacros = clamped,
                            customMacrosSynced = true
                        )
                    )
                }
            }

            is ControlMessage.LatencyImpulse -> {
                Log.d(TAG, "LatencyImpulse probe_id=${msg.probeId}")
                LinkStateRepository.update { it.copy(lastImpulseProbeId = msg.probeId) }
            }

            is ControlMessage.Heartbeat -> {
                // Resets socket read timeout (6s watchdog).
            }

            else -> Unit
        }
    }

    private fun handleUsbMediaClient(socket: Socket) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        val packetBuf = ByteArray(8192)
        val rxPlainBuf = ByteArray(8192)
        val lenBuf = ByteArray(2)
        val rxHeader = NectAdaCrypto.MutableMediaHeader()
        val pongBuf = ByteArray(NectAdaProto.MEDIA_HEADER_LEN + NectAdaCrypto.GCM_TAG_LEN)
        var installed = false
        try {
            // Require an active authenticated loopback or USB tether control session!
            val cipher = mediaCipher
            if (cipher == null || !isAuthorizedUsbDataPeer(socket)) {
                return
            }

            socket.tcpNoDelay = true
            socket.sendBufferSize = 256 * 1024
            socket.receiveBufferSize = 256 * 1024
            socket.soTimeout = 3_000
            val input = BufferedInputStream(socket.getInputStream(), 16 * 1024)
            val out = BufferedOutputStream(socket.getOutputStream(), 64 * 1024)

            // Authenticate the first packet under the active session's AES-256-GCM MediaCipher
            // BEFORE installing this socket (prevents local hijack of :49201!).
            val firstLen = NectAdaProto.readTcpMediaPacket(input, packetBuf, lenBuf)
            if (firstLen < NectAdaProto.MEDIA_HEADER_LEN + NectAdaCrypto.GCM_TAG_LEN) {
                return
            }
            val firstPlainLen = cipher.openInto(packetBuf, firstLen, rxPlainBuf, 0, rxHeader)
            if (firstPlainLen < 0) return

            synchronized(usbLock) {
                if (mediaCipher !== cipher) {
                    return
                }
                if (usbSocket != null && usbSocket !== socket) {
                    Log.i(TAG, "Replacing stale USB media socket (:49201) with newly authenticated stream")
                    runCatching { usbOut?.close() }
                    runCatching { usbSocket?.close() }
                }
                usbSocket = socket
                usbOut = out
                installed = true
            }
            socket.soTimeout = 0

            val usbTargetMs = latencyMode.targetBufferMs(isUsb = true)
            AudioBridge.setTargetBufferMs(usbTargetMs)
            LinkStateRepository.update { it.copy(targetBufferMs = usbTargetMs) }
            refreshLinkStatus()
            Log.i(TAG, "Authenticated USB AES-256-GCM media stream connected")

            handleAuthenticatedMediaPacket(
                header = rxHeader,
                payload = rxPlainBuf,
                payloadLen = firstPlainLen,
                pongBuf = pongBuf,
                fromUsb = true,
                senderAddr = null
            )

            while (running.get()) {
                val activeCipher = mediaCipher ?: break
                if (activeCipher !== cipher) break
                val len = NectAdaProto.readTcpMediaPacket(input, packetBuf, lenBuf)
                if (len < 0) break
                if (len < NectAdaProto.MEDIA_HEADER_LEN + NectAdaCrypto.GCM_TAG_LEN) continue
                val plainLen = activeCipher.openInto(packetBuf, len, rxPlainBuf, 0, rxHeader)
                if (plainLen < 0) continue
                handleAuthenticatedMediaPacket(
                    header = rxHeader,
                    payload = rxPlainBuf,
                    payloadLen = plainLen,
                    pongBuf = pongBuf,
                    fromUsb = true,
                    senderAddr = null
                )
            }
        } catch (e: IOException) {
            if (running.get() && installed) {
                Log.i(TAG, "USB media stream disconnected: ${e.message}")
            }
        } finally {
            if (installed) {
                val clearedActive = synchronized(usbLock) {
                    if (usbSocket === socket) {
                        runCatching { usbOut?.close() }
                        runCatching { usbSocket?.close() }
                        usbOut = null
                        usbSocket = null
                        true
                    } else {
                        runCatching { socket.close() }
                        false
                    }
                }
                if (clearedActive && running.get()) {
                    val fallbackTargetMs = latencyMode.targetBufferMs(
                        isUsb = pcControlIsUsbTether
                    )
                    AudioBridge.setTargetBufferMs(fallbackTargetMs)
                    LinkStateRepository.update { it.copy(targetBufferMs = fallbackTargetMs) }
                    refreshLinkStatus()
                }
            } else {
                runCatching { socket.close() }
            }
        }
    }

    private fun handleUsbVideoClient(socket: Socket) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_DISPLAY)
        var packetBuf = ByteArray(256 * 1024)
        var rxPlainBuf = ByteArray(256 * 1024)
        val lenBuf = ByteArray(4)
        val rxHeader = NectAdaCrypto.MutableMediaHeader()
        var installed = false

        fun readGrowingVideoPacket(input: BufferedInputStream): Int {
            if (!NectAdaProto.readFullyOrEof(input, lenBuf, 0, 4)) return -1
            val lenLong = NectAdaProto.getU32Le(lenBuf, 0)
            if (lenLong <= 0L) return 0
            if (lenLong > NectAdaProto.MAX_USB_VIDEO_FRAME_BYTES.toLong()) {
                throw IOException("Oversized USB video packet: $lenLong B")
            }
            val len = lenLong.toInt()
            if (len > packetBuf.size) {
                val grown = minOf(
                    NectAdaProto.MAX_USB_VIDEO_FRAME_BYTES,
                    maxOf(len, packetBuf.size * 2)
                )
                packetBuf = ByteArray(grown)
            }
            val neededPlain = (len - NectAdaProto.MEDIA_HEADER_LEN - NectAdaCrypto.GCM_TAG_LEN)
                .coerceAtLeast(0)
            if (neededPlain > rxPlainBuf.size) {
                val grown = minOf(
                    NectAdaProto.MAX_USB_VIDEO_FRAME_BYTES,
                    maxOf(neededPlain, rxPlainBuf.size * 2)
                )
                rxPlainBuf = ByteArray(grown)
            }
            if (!NectAdaProto.readFullyOrEof(input, packetBuf, 0, len)) return -1
            return len
        }

        fun dispatchDisplayVideoIfApplicable(plainLen: Int) {
            if (plainLen > 0 && rxHeader.streamId == NectAdaProto.StreamId.DISPLAY_VIDEO) {
                displayRxFramesWindow.incrementAndGet()
                displayRxBytesWindow.addAndGet(plainLen.toLong())
                val isKeyframe = (rxHeader.flags and NectAdaProto.Flags.END_OR_KEYFRAME) != 0
                val isHevc = (rxHeader.flags and NectAdaProto.Flags.VIDEO_HEVC) != 0
                displayFrameListener?.invoke(
                    rxPlainBuf,
                    plainLen,
                    rxHeader.timestampUs,
                    isKeyframe,
                    isHevc
                )
            }
        }

        try {
            // Require an active authenticated loopback or USB tether control session!
            val cipher = mediaCipher
            if (cipher == null || !isAuthorizedUsbDataPeer(socket)) {
                return
            }

            socket.tcpNoDelay = true
            socket.sendBufferSize = 512 * 1024
            socket.receiveBufferSize = 512 * 1024
            socket.soTimeout = 3_000
            val input = BufferedInputStream(socket.getInputStream(), 64 * 1024)
            val out = BufferedOutputStream(socket.getOutputStream(), 256 * 1024)

            // Authenticate the first 4-byte-prefixed packet under the active session's MediaCipher
            // BEFORE installing this socket (prevents local hijack of :49203!).
            val firstLen = NectAdaProto.readTcpVideoPacket(input, packetBuf, lenBuf)
            if (firstLen < NectAdaProto.MEDIA_HEADER_LEN + NectAdaCrypto.GCM_TAG_LEN) {
                return
            }
            val firstPlainLen = cipher.openInto(packetBuf, firstLen, rxPlainBuf, 0, rxHeader)
            if (firstPlainLen < 0) return

            synchronized(usbVideoLock) {
                if (mediaCipher !== cipher) {
                    return
                }
                if (usbVideoSocket != null && usbVideoSocket !== socket) {
                    Log.i(TAG, "Replacing stale USB video socket (:49203) with newly authenticated pipe")
                    runCatching { usbVideoOut?.close() }
                    runCatching { usbVideoSocket?.close() }
                }
                usbVideoSocket = socket
                usbVideoOut = out
                installed = true
            }
            socket.soTimeout = 0

            LinkStateRepository.update { it.copy(usbVideoDedicated = true) }
            refreshLinkStatus()
            Log.i(TAG, "Authenticated full-duplex USB video pipe (:49203) connected")

            dispatchDisplayVideoIfApplicable(firstPlainLen)

            // Full-duplex receive loop: decrypt PC -> Android DISPLAY_VIDEO frames on :49203
            // while camera TX shares the outbound direction of the same pipe.
            while (running.get()) {
                val activeCipher = mediaCipher ?: break
                if (activeCipher !== cipher) break
                val n = readGrowingVideoPacket(input)
                if (n < 0) break
                if (n < NectAdaProto.MEDIA_HEADER_LEN + NectAdaCrypto.GCM_TAG_LEN) continue
                val plainLen = activeCipher.openInto(packetBuf, n, rxPlainBuf, 0, rxHeader)
                if (plainLen <= 0) continue
                dispatchDisplayVideoIfApplicable(plainLen)
            }
        } catch (e: IOException) {
            if (running.get() && installed) {
                Log.i(TAG, "USB video pipe (:49203) disconnected: ${e.message}")
            }
        } finally {
            if (installed) {
                val clearedActive = synchronized(usbVideoLock) {
                    if (usbVideoSocket === socket) {
                        runCatching { usbVideoOut?.close() }
                        runCatching { usbVideoSocket?.close() }
                        usbVideoOut = null
                        usbVideoSocket = null
                        true
                    } else {
                        runCatching { socket.close() }
                        false
                    }
                }
                if (clearedActive) {
                    LinkStateRepository.update { it.copy(usbVideoDedicated = false) }
                    if (running.get()) {
                        refreshLinkStatus()
                    }
                }
            } else {
                runCatching { socket.close() }
            }
        }
    }

    private fun handleAuthenticatedMediaPacket(
        header: NectAdaCrypto.MutableMediaHeader,
        payload: ByteArray,
        payloadLen: Int,
        pongBuf: ByteArray,
        @Suppress("UNUSED_PARAMETER") fromUsb: Boolean,
        @Suppress("UNUSED_PARAMETER") senderAddr: InetAddress?
    ) {
        when (header.streamId) {
            NectAdaProto.StreamId.SPEAKER_PCM -> {
                if (!speakerWanted || payloadLen <= 0) return
                val is24Bit = (header.flags and NectAdaProto.Flags.PCM_24BIT) != 0
                val isStereo = (header.flags and NectAdaProto.Flags.STEREO) != 0
                AudioBridge.pushSpeakerPcm(
                    data = payload,
                    offset = 0,
                    length = payloadLen,
                    is24Bit = is24Bit,
                    isStereo = isStereo
                )
            }

            NectAdaProto.StreamId.PING -> {
                val cipher = mediaCipher ?: return
                val pongHeader = NectAdaProto.MediaHeader(
                    streamId = NectAdaProto.StreamId.PONG,
                    flags = 0,
                    seq = header.seq,
                    timestampUs = header.timestampUs
                )
                val pongLen = cipher.sealInto(pongHeader, EMPTY_BYTES, 0, 0, pongBuf, 0)
                sendUsbMediaPacket(pongBuf, pongLen)
            }

            else -> Unit
        }
    }

    private fun runMicCaptureLoop() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        val pcmBuf = ByteArray(NectAdaProto.AUDIO_FRAME_SAMPLES * 2 * 2) // max stereo 16-bit
        val sealedMicBuf = ByteArray(
            NectAdaProto.MEDIA_HEADER_LEN + pcmBuf.size + NectAdaCrypto.GCM_TAG_LEN
        )

        while (running.get()) {
            if (!micWanted || mediaCipher == null) {
                micActiveLock.lock()
                try {
                    while (running.get() && (!micWanted || mediaCipher == null)) {
                        micActiveSignal.await()
                    }
                } catch (_: InterruptedException) {
                    if (!running.get()) break
                } finally {
                    micActiveLock.unlock()
                }
                continue
            }

            val framesRead = AudioBridge.waitAndReadMicPcm(
                outBytes = pcmBuf,
                dstOffset = 0,
                maxFrames = NectAdaProto.AUDIO_FRAME_SAMPLES,
                timeoutMs = 50
            )
            if (framesRead <= 0) continue

            val cipher = mediaCipher ?: continue
            val ch = cachedMicChannels
            val payloadBytes = framesRead * ch * 2
            val isStereo = (ch == 2)
            val flags = if (isStereo) NectAdaProto.Flags.STEREO else 0

            val hdr = NectAdaProto.MediaHeader(
                streamId = NectAdaProto.StreamId.MIC_PCM,
                flags = flags,
                seq = micSeq.next(),
                timestampUs = System.nanoTime() / 1000L
            )
            val sealedLen = cipher.sealInto(hdr, pcmBuf, 0, payloadBytes, sealedMicBuf, 0)
            sendUpstreamAudioPacket(sealedMicBuf, sealedLen)
        }
    }

    private fun sendVideoFrame(
        annexB: ByteArray,
        length: Int,
        timestampUs: Long,
        isKeyframe: Boolean,
        isHevc: Boolean
    ) {
        if (!running.get() || length <= 0) return
        val cipher = mediaCipher ?: return
        val fid = videoFrameId.getAndIncrement() and 0xFFFF

        // Fast path: dedicated USB whole-frame video pipe (:49203, 4-byte LE length prefix)
        // Sends the entire Annex-B frame in 1 packet (0 fragmentation, 0 contention with :49201 audio).
        if (usbVideoOut != null && length <= NectAdaProto.MAX_USB_VIDEO_FRAME_BYTES - 64) {
            val rawLen = NectAdaProto.MEDIA_HEADER_LEN + NectAdaProto.VIDEO_FRAG_HEADER_LEN + length
            val requiredSealLen = rawLen + NectAdaCrypto.GCM_TAG_LEN
            if (videoFragBuf.size < rawLen) {
                videoFragBuf = ByteArray(rawLen)
            }
            if (videoSealBuf.size < requiredSealLen) {
                videoSealBuf = ByteArray(requiredSealLen)
            }

            var headerFlags = 0
            if (isKeyframe) headerFlags = headerFlags or NectAdaProto.Flags.END_OR_KEYFRAME
            if (isHevc) headerFlags = headerFlags or NectAdaProto.Flags.VIDEO_HEVC

            NectAdaProto.MediaHeader(
                streamId = NectAdaProto.StreamId.VIDEO_CHUNK,
                flags = headerFlags,
                seq = videoSeq.next(),
                timestampUs = timestampUs
            ).encodeInto(videoFragBuf, 0)
            NectAdaProto.VideoFragHeader(
                frameId = fid,
                fragIdx = 0,
                fragCount = 1
            ).encodeInto(videoFragBuf, NectAdaProto.MEDIA_HEADER_LEN)
            System.arraycopy(
                annexB,
                0,
                videoFragBuf,
                NectAdaProto.MEDIA_HEADER_LEN + NectAdaProto.VIDEO_FRAG_HEADER_LEN,
                length
            )

            val sealedLen = cipher.sealRawInto(videoFragBuf, rawLen, videoSealBuf, 0)
            if (sendUsbVideoPacket(videoSealBuf, sealedLen)) {
                return
            }
        }

        if (!isUsbActive()) return
        val maxChunk = if (length <= NectAdaProto.MAX_TCP_SINGLE_VIDEO_PAYLOAD) {
            NectAdaProto.MAX_TCP_SINGLE_VIDEO_PAYLOAD
        } else {
            NectAdaProto.MAX_TCP_SPLIT_VIDEO_PAYLOAD
        }

        val requiredFragLen =
            NectAdaProto.MEDIA_HEADER_LEN + NectAdaProto.VIDEO_FRAG_HEADER_LEN + minOf(maxChunk, length)
        if (videoFragBuf.size < requiredFragLen) {
            videoFragBuf = ByteArray(requiredFragLen)
        }
        val requiredSealLen = requiredFragLen + NectAdaCrypto.GCM_TAG_LEN
        if (videoSealBuf.size < requiredSealLen) {
            videoSealBuf = ByteArray(requiredSealLen)
        }

        val emitted = NectAdaProto.forEachVideoFragment(
            frameId = fid,
            seqCounter = videoSeq,
            timestampUs = timestampUs,
            isKeyframe = isKeyframe,
            isHevc = isHevc,
            annexB = annexB,
            annexBLen = length,
            maxChunk = maxChunk,
            scratchBuf = videoFragBuf
        ) { fragBuf, fragLen ->
            val sealedLen = cipher.sealRawInto(fragBuf, fragLen, videoSealBuf, 0)
            sendUsbMediaPacket(videoSealBuf, sealedLen)
        }
        if (emitted == 0) {
            Log.w(TAG, "Dropped oversized video frame ($length B, maxChunk=$maxChunk)")
        }
    }

    private fun sendUsbVideoPacket(packet: ByteArray, length: Int): Boolean {
        if (length !in 1..NectAdaProto.MAX_USB_VIDEO_FRAME_BYTES) return false
        var sent = false
        var droppedPipe = false
        synchronized(usbVideoLock) {
            val out = usbVideoOut ?: return false
            try {
                NectAdaProto.writeTcpVideoPacket(out, packet, length, usbVideoLenBuf)
                sent = true
            } catch (e: IOException) {
                Log.w(TAG, "USB video pipe (:49203) send failed; falling back to :49201", e)
                runCatching { usbVideoOut?.close() }
                runCatching { usbVideoSocket?.close() }
                usbVideoOut = null
                usbVideoSocket = null
                droppedPipe = true
            }
        }
        if (droppedPipe) {
            LinkStateRepository.update { it.copy(usbVideoDedicated = false) }
            if (running.get()) {
                refreshLinkStatus()
            }
        }
        return sent
    }

    private fun sendUpstreamAudioPacket(sealedPacket: ByteArray, length: Int = sealedPacket.size) {
        if (isUsbActive()) {
            sendUsbMediaPacket(sealedPacket, length)
        }
    }

    private fun sendUsbMediaPacket(packet: ByteArray, length: Int = packet.size) {
        if (length !in 1..65_535) return
        synchronized(usbLock) {
            val out = usbOut ?: return
            try {
                NectAdaProto.putU16Le(usbTxFrameBuf, 0, length)
                System.arraycopy(packet, 0, usbTxFrameBuf, 2, length)
                out.write(usbTxFrameBuf, 0, 2 + length)
                out.flush()
            } catch (e: IOException) {
                Log.w(TAG, "USB media send failed; closing dead media socket", e)
                runCatching { usbOut?.close() }
                runCatching { usbSocket?.close() }
                usbOut = null
                usbSocket = null
            }
        }
    }

    private fun sendEncryptedControlMessage(msg: ControlMessage) {
        synchronized(controlWriteLock) {
            val out = controlOut ?: return
            val cipher = ctrlTxCipher ?: return
            try {
                NectAdaProto.writeEncryptedControlFrame(out, cipher, msg)
            } catch (e: IOException) {
                Log.w(TAG, "Encrypted control send failed; closing dead control socket: ${e.message}")
                runCatching { controlSocket?.close() }
            }
        }
    }

    private fun publishTelemetry() {
        if (!running.get()) return
        // Lightweight USB tether listener sync every 500ms catches OEMs (e.g. Infinix XOS)
        // that suppress TETHER_STATE_CHANGED broadcasts.
        syncUsbTetherListeners()

        val batteryPct = cachedBatteryPct
        val tempC = cachedTempC
        val rawFill = AudioBridge.bufferFillMs
        val fillMs = if (rawFill.isFinite()) rawFill else 0f
        val safeTemp = if (tempC.isFinite()) tempC else 0f
        val underruns = AudioBridge.underrunCount
        val overruns = AudioBridge.overrunCount
        val oled = LinkStateRepository.state.value.oledBlackout
        val localIp = cachedLocalIp

        val nowNs = System.nanoTime()
        val prevNs = lastDisplayTelemetryNs
        if (prevNs == 0L) {
            lastDisplayTelemetryNs = nowNs
        } else {
            val elapsedNs = nowNs - prevNs
            if (elapsedNs >= 950_000_000L) {
                val frames = displayRxFramesWindow.getAndSet(0)
                val bytes = displayRxBytesWindow.getAndSet(0L)
                val elapsedSec = elapsedNs / 1_000_000_000.0
                cachedDisplayRxFps = (frames / elapsedSec).toFloat()
                cachedDisplayRxMbps = ((bytes * 8.0) / (elapsedSec * 1_000_000.0)).toFloat()
                lastDisplayTelemetryNs = nowNs
            }
        }
        val displayRxFps = cachedDisplayRxFps
        val displayRxMbps = cachedDisplayRxMbps

        LinkStateRepository.update {
            it.copy(
                localIp = localIp,
                usbTetherIp = cachedUsbTether?.ip,
                bufferFillMs = fillMs,
                underruns = underruns,
                overruns = overruns,
                batteryPct = batteryPct,
                tempC = safeTemp,
                thermalStatusLabel = cachedThermalLabel,
                bypassChargingHint = cachedBypassChargingHint,
                speakerModeLabel = cachedSpeakerModeLabel,
                display = if (it.display.active) {
                    it.display.copy(rxFps = displayRxFps, rxMbps = displayRxMbps)
                } else {
                    it.display.copy(rxFps = 0f, rxMbps = 0f)
                }
            )
        }

        // Only send telemetry over an authenticated encrypted control channel!
        if (controlOut != null && ctrlTxCipher != null) {
            sendEncryptedControlMessage(
                ControlMessage.PhoneTelemetry(
                    bufferFillMs = fillMs,
                    underruns = underruns,
                    overruns = overruns,
                    batteryPct = batteryPct,
                    tempC = safeTemp,
                    oledBlackout = oled
                )
            )
        }
    }

    private fun isUsbActive(): Boolean = usbOut != null

    private fun refreshLinkStatus() {
        val hasAuthControl = synchronized(controlWriteLock) { controlOut != null && ctrlTxCipher != null }
        val status = when {
            !running.get() -> LinkStatus.IDLE
            hasAuthControl -> LinkStatus.USB_TETHER_LINK
            else -> LinkStatus.LISTENING
        }
        val tether = cachedUsbTether
        val detail = when (status) {
            LinkStatus.USB_TETHER_LINK -> if (usbVideoOut != null) {
                "AES-256-GCM · USB Tether dual-pipe active"
            } else {
                "AES-256-GCM · USB Tether active"
            }
            LinkStatus.LISTENING -> if (tether != null) {
                "USB Tether ready (${tether.ip}:${NectAdaProto.CONTROL_PORT})"
            } else {
                "Enable USB Tethering in phone settings to link"
            }
            LinkStatus.ERROR -> "Link error"
            LinkStatus.IDLE -> "Idle"
        }

        LinkStateRepository.update {
            it.copy(
                status = status,
                statusDetail = detail,
                encrypted = hasAuthControl,
                usbVideoDedicated = (usbVideoOut != null)
            )
        }
        updateNotification(detail)
    }

    private fun closeActiveControl() {
        synchronized(controlWriteLock) {
            runCatching { controlOut?.close() }
            runCatching { controlSocket?.close() }
            controlOut = null
            controlSocket = null
            ctrlTxCipher = null
        }
    }

    private fun closeActiveUsb() {
        synchronized(usbLock) {
            runCatching { usbOut?.close() }
            runCatching { usbSocket?.close() }
            usbOut = null
            usbSocket = null
        }
        synchronized(usbVideoLock) {
            runCatching { usbVideoOut?.close() }
            runCatching { usbVideoSocket?.close() }
            usbVideoOut = null
            usbVideoSocket = null
        }
    }

    private fun buildNotification(text: String): Notification {
        val launchIntent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP
        }
        val openPending = PendingIntent.getActivity(
            this,
            0,
            launchIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )

        val stopIntent = Intent(this, LinkForegroundService::class.java).apply {
            action = ACTION_STOP
        }
        val stopPending = PendingIntent.getService(
            this,
            1,
            stopIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )

        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.stat_sys_data_bluetooth)
            .setContentTitle(getString(R.string.notif_title))
            .setContentText(text)
            .setContentIntent(openPending)
            .setOngoing(true)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .addAction(0, getString(R.string.notif_action_stop), stopPending)
            .build()
    }

    private fun updateNotification(text: String) {
        if (!ServicePermissions.hasNotifications(this)) return
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        runCatching { nm.notify(NOTIFICATION_ID, buildNotification(text)) }
    }

    private fun enqueueDockActionInternal(action: DockAction) {
        dockSendExecutor?.execute {
            if (controlOut != null && ctrlTxCipher != null) {
                sendEncryptedControlMessage(ControlMessage.DockActionMessage(action))
            }
        }
    }

    private fun enqueueRunStratagemInternal(sequence: List<StratagemDir>, useArrows: Boolean) {
        if (sequence.isEmpty() || sequence.size > 12) return
        dockSendExecutor?.execute {
            if (controlOut != null && ctrlTxCipher != null) {
                sendEncryptedControlMessage(ControlMessage.RunStratagem(sequence, useArrows))
            }
        }
    }

    private fun enqueueRunCustomMacroInternal(id: String) {
        val trimmed = id.trim()
        if (trimmed.isEmpty()) return
        dockSendExecutor?.execute {
            if (controlOut != null && ctrlTxCipher != null) {
                sendEncryptedControlMessage(ControlMessage.RunCustomMacro(trimmed))
            }
        }
    }

    private fun enqueueHidMouseMoveInternal(dx: Int, dy: Int) {
        if (dx == 0 && dy == 0) return
        val exec = hidSendExecutor ?: return
        pendingMoveDx.addAndGet(dx)
        pendingMoveDy.addAndGet(dy)
        if (moveFlushScheduled.compareAndSet(false, true)) {
            runCatching { exec.execute { flushPendingMoveOnExecutor() } }
        }
    }

    private fun enqueueHidMouseMoveAbsInternal(xNorm: Int, yNorm: Int) {
        val exec = hidSendExecutor ?: return
        val x = xNorm.coerceIn(0, 65_535)
        val y = yNorm.coerceIn(0, 65_535)
        val packed = ((x.toLong() and 0xFFFFL) shl 16) or (y.toLong() and 0xFFFFL)
        pendingAbsMove.set(packed)
        if (absMoveFlushScheduled.compareAndSet(false, true)) {
            runCatching { exec.execute { flushPendingAbsMoveOnExecutor() } }
        }
    }

    private fun enqueueHidDiscreteEventInternal(event: HidEvent) {
        val exec = hidSendExecutor ?: return
        runCatching {
            exec.execute {
                flushPendingMoveOnExecutor()
                flushPendingAbsMoveOnExecutor()
                sendHidEventOnExecutor(event)
            }
        }
    }

    private fun flushPendingAbsMoveOnExecutor() {
        repeat(2) {
            absMoveFlushScheduled.set(false)
            val packed = pendingAbsMove.getAndSet(NO_ABS_MOVE)
            if (packed != NO_ABS_MOVE) {
                val x = ((packed ushr 16) and 0xFFFFL).toInt()
                val y = (packed and 0xFFFFL).toInt()
                sendHidEventOnExecutor(HidEvent.MouseMoveAbs(xNorm = x, yNorm = y))
            }
            if (pendingAbsMove.get() == NO_ABS_MOVE) {
                return
            }
        }
        if (pendingAbsMove.get() != NO_ABS_MOVE &&
            absMoveFlushScheduled.compareAndSet(false, true)
        ) {
            runCatching { hidSendExecutor?.execute { flushPendingAbsMoveOnExecutor() } }
        }
    }

    private fun enqueueRequestDisplayKeyframeInternal() {
        dockSendExecutor?.execute {
            if (controlOut != null && ctrlTxCipher != null) {
                sendEncryptedControlMessage(ControlMessage.RequestDisplayKeyframe)
            }
        }
    }

    private fun enqueueSetDisplayActiveInternal(enabled: Boolean) {
        dockSendExecutor?.execute {
            if (controlOut != null && ctrlTxCipher != null) {
                sendEncryptedControlMessage(ControlMessage.SetDisplayActive(enabled))
            }
        }
    }

    private fun flushPendingMoveOnExecutor() {
        // Set `moveFlushScheduled = false` before atomically draining deltas so any delta arriving
        // concurrently triggers a fresh schedule, and re-check once so no final 1-px move strands.
        repeat(2) {
            moveFlushScheduled.set(false)
            val dx = pendingMoveDx.getAndSet(0)
            val dy = pendingMoveDy.getAndSet(0)
            if (dx != 0 || dy != 0) {
                sendHidEventOnExecutor(
                    HidEvent.MouseMove(
                        dx = dx.coerceIn(-2048, 2048),
                        dy = dy.coerceIn(-2048, 2048)
                    )
                )
            }
            if (pendingMoveDx.get() == 0 && pendingMoveDy.get() == 0) {
                return
            }
        }
        if ((pendingMoveDx.get() != 0 || pendingMoveDy.get() != 0) &&
            moveFlushScheduled.compareAndSet(false, true)
        ) {
            runCatching { hidSendExecutor?.execute { flushPendingMoveOnExecutor() } }
        }
    }

    private fun sendHidEventOnExecutor(event: HidEvent) {
        val cipher = mediaCipher ?: return
        if (!isUsbActive()) return
        event.encodeInto(hidPayloadBuf, 0)
        val hdr = NectAdaProto.MediaHeader(
            streamId = NectAdaProto.StreamId.HID_INPUT,
            flags = 0,
            seq = hidSeq.next(),
            timestampUs = System.nanoTime() / 1000L
        )
        val sealedLen = cipher.sealInto(
            hdr,
            hidPayloadBuf,
            0,
            NectAdaProto.HID_PACKET_LEN,
            hidSealBuf,
            0
        )
        sendUsbMediaPacket(hidSealBuf, sealedLen)
    }

    private fun enqueueInputTextInternal(text: String) {
        if (text.isEmpty()) return
        val exec = dockSendExecutor ?: return
        val maxChars = NectAdaProto.MAX_INPUT_TEXT_CHARS
        runCatching {
            exec.execute {
                if (controlOut == null || ctrlTxCipher == null) return@execute
                var start = 0
                while (start < text.length) {
                    var end = minOf(start + maxChars, text.length)
                    if (end < text.length &&
                        end > start + 1 &&
                        Character.isHighSurrogate(text[end - 1]) &&
                        Character.isLowSurrogate(text[end])
                    ) {
                        end -= 1
                    }
                    val chunk = text.substring(start, end)
                    sendEncryptedControlMessage(ControlMessage.InputText(chunk))
                    start = end
                }
            }
        }
    }

    private fun pushDockModeTelemetryNow() {
        dockSendExecutor?.execute {
            if (controlOut != null && ctrlTxCipher != null) {
                val snap = LinkStateRepository.state.value
                sendEncryptedControlMessage(
                    ControlMessage.PhoneTelemetry(
                        bufferFillMs = snap.bufferFillMs,
                        underruns = snap.underruns,
                        overruns = snap.overruns,
                        batteryPct = snap.batteryPct,
                        tempC = snap.tempC,
                        oledBlackout = snap.oledBlackout
                    )
                )
            }
        }
    }

    companion object {
        private val activeInstance = AtomicReference<LinkForegroundService?>(null)

        @Volatile
        private var displayFrameListener: DisplayFrameListener? = null

        fun registerDisplayFrameListener(listener: DisplayFrameListener) {
            displayFrameListener = listener
        }

        fun unregisterDisplayFrameListener() {
            displayFrameListener = null
        }

        fun sendDockAction(action: DockAction) {
            activeInstance.get()?.enqueueDockActionInternal(action)
        }

        fun sendRunStratagem(sequence: List<StratagemDir>, useArrows: Boolean) {
            activeInstance.get()?.enqueueRunStratagemInternal(sequence, useArrows)
        }

        fun sendRunCustomMacro(id: String) {
            activeInstance.get()?.enqueueRunCustomMacroInternal(id)
        }

        fun notifyDockModeChanged() {
            activeInstance.get()?.pushDockModeTelemetryNow()
        }

        fun sendHidMouseMove(dx: Int, dy: Int) {
            activeInstance.get()?.enqueueHidMouseMoveInternal(dx, dy)
        }

        fun sendHidMouseMoveAbs(xNorm: Int, yNorm: Int) {
            activeInstance.get()?.enqueueHidMouseMoveAbsInternal(xNorm, yNorm)
        }

        fun sendHidTouchContact(contactId: Int, phase: TouchPhase, xNorm: Int, yNorm: Int) {
            activeInstance.get()?.enqueueHidDiscreteEventInternal(
                HidEvent.TouchContact(
                    contactId = contactId.coerceIn(0, 4),
                    phase = phase,
                    xNorm = xNorm.coerceIn(0, 65_535),
                    yNorm = yNorm.coerceIn(0, 65_535)
                )
            )
        }

        fun sendRequestDisplayKeyframe() {
            activeInstance.get()?.enqueueRequestDisplayKeyframeInternal()
        }

        fun sendSetDisplayActive(enabled: Boolean) {
            activeInstance.get()?.enqueueSetDisplayActiveInternal(enabled)
        }

        fun sendHidMouseButton(button: HidButton, pressed: Boolean) {
            activeInstance.get()?.enqueueHidDiscreteEventInternal(
                HidEvent.MouseButton(button = button, pressed = pressed)
            )
        }

        fun sendHidMouseWheel(deltaX: Int, deltaY: Int) {
            if (deltaX == 0 && deltaY == 0) return
            activeInstance.get()?.enqueueHidDiscreteEventInternal(
                HidEvent.MouseWheel(deltaX = deltaX, deltaY = deltaY)
            )
        }

        fun sendHidKey(scan: Int, extended: Boolean, pressed: Boolean) {
            activeInstance.get()?.enqueueHidDiscreteEventInternal(
                HidEvent.KeyEvent(scan = scan, extended = extended, pressed = pressed)
            )
        }

        fun sendHidReleaseAll() {
            activeInstance.get()?.enqueueHidDiscreteEventInternal(HidEvent.ReleaseAll)
        }

        fun sendInputText(text: String) {
            activeInstance.get()?.enqueueInputTextInternal(text)
        }

        private fun normalizeAppVersion(raw: String?): String? {
            val cleaned = raw?.trim()?.trimStart('v', 'V')?.trim()
            return cleaned?.takeIf { it.isNotEmpty() }
        }

        private const val TAG = "LinkForegroundService"
        private const val NO_ABS_MOVE = -1L
        private val EMPTY_BYTES = ByteArray(0)
        const val CHANNEL_ID = "nectada_link_channel"
        private const val NOTIFICATION_ID = 49200
        private const val HANDSHAKE_TIMEOUT_MS = 8_000
        private const val HEARTBEAT_TIMEOUT_MS = 6_000
        private const val MAX_AUTH_FAILURES = 3
        private const val AUTH_LOCKOUT_MS = 30_000L

        const val ACTION_START = "com.nectada.action.START"
        const val ACTION_STOP = "com.nectada.action.STOP"
        const val ACTION_TOGGLE_BLACKOUT = "com.nectada.action.TOGGLE_BLACKOUT"
        const val ACTION_ROTATE_PIN = "com.nectada.action.ROTATE_PIN"
        const val ACTION_UNPAIR_ALL = "com.nectada.action.UNPAIR_ALL"
        private const val ACTION_TETHER_STATE_CHANGED = "android.net.conn.TETHER_STATE_CHANGED"
        private const val ACTION_USB_STATE = "android.hardware.usb.action.USB_STATE"

        fun ensureNotificationChannel(context: Context) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
                if (nm.getNotificationChannel(CHANNEL_ID) == null) {
                    val channel = NotificationChannel(
                        CHANNEL_ID,
                        context.getString(R.string.notif_channel_name),
                        NotificationManager.IMPORTANCE_LOW
                    ).apply {
                        description = context.getString(R.string.notif_channel_desc)
                        setShowBadge(false)
                        enableVibration(false)
                        setSound(null, null)
                    }
                    nm.createNotificationChannel(channel)
                }
            }
        }
    }
}
