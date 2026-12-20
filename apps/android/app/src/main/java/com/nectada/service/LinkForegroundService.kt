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
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.BatteryManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.os.Process
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.nectada.MainActivity
import com.nectada.R
import com.nectada.audio.AudioBridge
import com.nectada.camera.CameraStreamConfig
import com.nectada.camera.LowLatencyCamera
import com.nectada.net.AndroidTrustStore
import com.nectada.net.AuthMode
import com.nectada.net.ControlMessage
import com.nectada.net.LatencyMode
import com.nectada.net.NectAdaCrypto
import com.nectada.net.NectAdaProto
import com.nectada.net.NetworkInfo
import com.nectada.net.VideoPreset
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.IOException
import java.io.OutputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.locks.ReentrantLock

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
    private val udpAudioLock = Any()
    private val udpVideoLock = Any()
    private val sessionLock = Any()
    private val cameraControlLock = Any()
    private val micActiveLock = ReentrantLock()
    private val micActiveSignal = micActiveLock.newCondition()

    private lateinit var trustStore: AndroidTrustStore

    @Volatile
    private var wifiModeEnabled: Boolean = false

    @Volatile
    private var pairingPin: String = NectAdaCrypto.generateSixDigitPin()

    @Volatile
    private var controlServer: ServerSocket? = null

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
    private var usbServer: ServerSocket? = null

    @Volatile
    private var usbSocket: Socket? = null

    @Volatile
    private var usbOut: OutputStream? = null

    @Volatile
    private var usbVideoServer: ServerSocket? = null

    @Volatile
    private var usbVideoSocket: Socket? = null

    @Volatile
    private var usbVideoOut: BufferedOutputStream? = null

    @Volatile
    private var udpRecvSocket: DatagramSocket? = null

    @Volatile
    private var udpAudioSocket: DatagramSocket? = null

    @Volatile
    private var udpVideoSocket: DatagramSocket? = null

    @Volatile
    private var pcAddress: InetAddress? = null

    @Volatile
    private var pcUpstreamUdpPort: Int = NectAdaProto.MEDIA_UPSTREAM_PORT

    @Volatile
    private var pcControlIsLoopback: Boolean = false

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
    private val videoFrameId = AtomicInteger(0)

    // Pre-allocated single-buffer USB TCP frame (`[2B u16 len][sealed packet]`) guarded by `usbLock`
    private val usbTxFrameBuf = ByteArray(2 + 65_535)
    // Pre-allocated 4-byte LE length prefix for dedicated USB video pipe (`:49203`), guarded by `usbVideoLock`
    private val usbVideoLenBuf = ByteArray(4)

    // Reusable DatagramPackets for split WMM AC_VO (audio/pong) and AC_VI (video) sockets
    private val udpAudioTxPacket = DatagramPacket(EMPTY_BYTES, 0)
    private val udpVideoTxPacket = DatagramPacket(EMPTY_BYTES, 0)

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
    private var connectivityManager: ConnectivityManager? = null
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private var thermalPowerManager: PowerManager? = null
    private var thermalListener: Any? = null

    private data class FailureRecord(val failures: Int, val blockedUntilMs: Long)
    private val authFailures = ConcurrentHashMap<String, FailureRecord>()

    private var nsdManager: NsdManager? = null
    private var nsdListener: NsdManager.RegistrationListener? = null
    private var wifiLock: WifiManager.WifiLock? = null
    private var wakeLock: PowerManager.WakeLock? = null

    private var controlThread: Thread? = null
    private var usbThread: Thread? = null
    private var usbVideoThread: Thread? = null
    private var udpThread: Thread? = null
    private var micThread: Thread? = null
    private var telemetryScheduler: ScheduledExecutorService? = null
    private var camera: LowLatencyCamera? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        ensureNotificationChannel(this)
        trustStore = AndroidTrustStore(applicationContext)
        pairingPin = NectAdaCrypto.generateSixDigitPin()
        LinkStateRepository.update {
            it.copy(
                pairingPin = pairingPin,
                trustedPcCount = trustStore.trustedCount(),
                wifiModeEnabled = wifiModeEnabled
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
            ACTION_SET_WIFI_MODE -> {
                val wantWifi = intent.getBooleanExtra(EXTRA_WIFI_ENABLED, false)
                if (wantWifi != wifiModeEnabled) {
                    wifiModeEnabled = wantWifi
                    LinkStateRepository.update { it.copy(wifiModeEnabled = wantWifi) }
                    if (running.get()) {
                        stopBridge()
                        promoteToForeground()
                        if (running.compareAndSet(false, true)) {
                            startBridge()
                        }
                    }
                }
                return START_NOT_STICKY
            }
        }

        if (intent?.hasExtra(EXTRA_WIFI_ENABLED) == true) {
            wifiModeEnabled = intent.getBooleanExtra(EXTRA_WIFI_ENABLED, false)
        }
        promoteToForeground()
        if (running.compareAndSet(false, true)) {
            startBridge()
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        stopBridge()
        unregisterTelemetryReceivers()
        super.onDestroy()
    }

    private fun rotatePin() {
        pairingPin = NectAdaCrypto.generateSixDigitPin()
        LinkStateRepository.update { it.copy(pairingPin = pairingPin) }
    }

    private fun promoteToForeground() {
        val modeLabel = if (wifiModeEnabled) "Wi-Fi + USB" else "USB Only (Safe)"
        val notification = buildNotification("$modeLabel · Listening on :${NectAdaProto.CONTROL_PORT}")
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
        // Security (C-03): ONLY advertise mDNS when Wi-Fi mode is explicitly enabled!
        if (wifiModeEnabled) {
            registerMdns()
        } else {
            LinkStateRepository.update { it.copy(mdnsActive = false) }
        }

        AudioBridge.resetStats()
        AudioBridge.setSpeakerGain(speakerGain)
        AudioBridge.setMicGain(micGain)
        // Security (C-04): Do NOT activate speaker, mic, or camera while unauthenticated/listening!
        speakerWanted = false
        micWanted = false
        cameraWanted = false
        cachedSpeakerModeLabel = "AAUDIO STANDBY"
        cachedMicChannels = 1

        val initialTarget = latencyMode.targetBufferMs(isUsb = !wifiModeEnabled)
        val batteryOptIgnored = runCatching {
            val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
            pm.isIgnoringBatteryOptimizations(packageName)
        }.getOrDefault(true)
        LinkStateRepository.update {
            it.copy(
                serviceRunning = true,
                status = LinkStatus.LISTENING,
                localIp = localIp,
                wifiModeEnabled = wifiModeEnabled,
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
                statusDetail = if (wifiModeEnabled) {
                    "Encrypted Wi-Fi + USB listening on $localIp:${NectAdaProto.CONTROL_PORT}"
                } else {
                    "USB-Only Safe Mode (127.0.0.1:${NectAdaProto.CONTROL_PORT})"
                }
            )
        }

        if (wifiModeEnabled) {
            // Split Wi-Fi WMM queues: AC_VO (DSCP EF 0xB8) for 4ms audio/PONG, AC_VI (DSCP AF41 0x88) for video.
            udpAudioSocket = runCatching {
                DatagramSocket().apply {
                    trafficClass = NectAdaProto.DSCP_EF_TOS
                    sendBufferSize = 128 * 1024
                }
            }.onFailure {
                Log.e(TAG, "Failed to open UDP audio (AC_VO) socket", it)
            }.getOrNull()

            udpVideoSocket = runCatching {
                DatagramSocket().apply {
                    trafficClass = NectAdaProto.DSCP_AF41_TOS
                    sendBufferSize = 512 * 1024
                }
            }.onFailure {
                Log.e(TAG, "Failed to open UDP video (AC_VI) socket", it)
            }.getOrNull()
        }

        controlThread = Thread(::runControlServer, "NectAdaControl").apply { start() }
        usbThread = Thread(::runUsbMediaServer, "NectAdaUsbMedia").apply {
            priority = Thread.MAX_PRIORITY - 1
            start()
        }
        usbVideoThread = Thread(::runUsbVideoServer, "NectAdaUsbVideo").apply { start() }
        if (wifiModeEnabled) {
            udpThread = Thread(::runUdpMediaReceiver, "NectAdaUdpMedia").apply {
                priority = Thread.MAX_PRIORITY - 1
                start()
            }
        }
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
        unregisterMdns()
        teardownActiveSession(closeControl = true)

        runCatching { controlServer?.close() }
        runCatching { usbServer?.close() }
        runCatching { usbVideoServer?.close() }
        runCatching { udpRecvSocket?.close() }
        runCatching { udpAudioSocket?.close() }
        runCatching { udpVideoSocket?.close() }
        udpRecvSocket = null
        udpAudioSocket = null
        udpVideoSocket = null
        controlServer = null
        usbServer = null
        usbVideoServer = null

        signalMicLoop()
        listOf(controlThread, usbThread, usbVideoThread, udpThread, micThread).forEach { t ->
            if (t != null && t !== Thread.currentThread()) {
                runCatching { t.join(350L) }
            }
        }
        controlThread = null
        usbThread = null
        usbVideoThread = null
        udpThread = null
        micThread = null

        releaseLocks()

        cachedSpeakerModeLabel = "AAUDIO STANDBY"
        LinkStateRepository.update {
            it.copy(
                serviceRunning = false,
                status = LinkStatus.IDLE,
                encrypted = false,
                mdnsActive = false,
                hostName = null,
                speakerEnabled = false,
                micEnabled = false,
                cameraEnabled = false,
                usbVideoDedicated = false,
                oledBlackout = false,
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

        synchronized(sessionLock) {
            mediaCipher = null
            activeClientId = null
            pcAddress = null
            pcUpstreamUdpPort = NectAdaProto.MEDIA_UPSTREAM_PORT
            pcControlIsLoopback = false
        }

        if (closeControl) {
            closeActiveControl()
        }

        LinkStateRepository.update {
            it.copy(
                encrypted = false,
                hostName = null,
                speakerEnabled = false,
                micEnabled = false,
                cameraEnabled = false,
                usbVideoDedicated = false,
                oledBlackout = false,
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
        if (wifiModeEnabled) {
            try {
                val wm = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
                val mode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    WifiManager.WIFI_MODE_FULL_LOW_LATENCY
                } else {
                    @Suppress("DEPRECATION")
                    WifiManager.WIFI_MODE_FULL_HIGH_PERF
                }
                wifiLock = wm.createWifiLock(mode, "NectAda:LowLatencyWifi").apply {
                    setReferenceCounted(false)
                    acquire()
                }
            } catch (e: Exception) {
                Log.w(TAG, "Unable to acquire WifiLock", e)
            }
        }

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
            if (wifiLock?.isHeld == true) wifiLock?.release()
        }
        wifiLock = null
        runCatching {
            if (wakeLock?.isHeld == true) wakeLock?.release()
        }
        wakeLock = null
    }

    private fun registerMdns() {
        try {
            val manager = getSystemService(Context.NSD_SERVICE) as NsdManager
            nsdManager = manager
            val sanitizedModel = Build.MODEL
                .replace(Regex("[^A-Za-z0-9-]"), "-")
                .trim('-')
                .ifEmpty { "Android" }
            val serviceName = "NectAda-$sanitizedModel".take(32)
            val info = NsdServiceInfo().apply {
                this.serviceName = serviceName
                this.serviceType = NectAdaProto.MDNS_SERVICE_TYPE
                this.port = NectAdaProto.CONTROL_PORT
            }
            val listener = object : NsdManager.RegistrationListener {
                override fun onServiceRegistered(serviceInfo: NsdServiceInfo) {
                    Log.i(TAG, "mDNS registered: ${serviceInfo.serviceName}")
                    LinkStateRepository.update { it.copy(mdnsActive = true) }
                }

                override fun onRegistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                    Log.w(TAG, "mDNS registration failed: $errorCode")
                    LinkStateRepository.update { it.copy(mdnsActive = false) }
                }

                override fun onServiceUnregistered(serviceInfo: NsdServiceInfo) {
                    LinkStateRepository.update { it.copy(mdnsActive = false) }
                }

                override fun onUnregistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                    Log.w(TAG, "mDNS unregistration failed: $errorCode")
                }
            }
            nsdListener = listener
            manager.registerService(info, NsdManager.PROTOCOL_DNS_SD, listener)
        } catch (e: Exception) {
            Log.w(TAG, "mDNS unavailable", e)
        }
    }

    private fun unregisterMdns() {
        val manager = nsdManager
        val listener = nsdListener
        nsdListener = null
        if (manager != null && listener != null) {
            runCatching { manager.unregisterService(listener) }
        }
        LinkStateRepository.update { it.copy(mdnsActive = false) }
    }

    private fun runControlServer() {
        try {
            // Security (C-03): Bind strictly to 127.0.0.1 in USB-Only mode!
            val bindHost = if (wifiModeEnabled) "0.0.0.0" else "127.0.0.1"
            val server = ServerSocket().apply {
                reuseAddress = true
                bind(InetSocketAddress(bindHost, NectAdaProto.CONTROL_PORT))
            }
            controlServer = server
            Log.i(TAG, "Control TCP listening on $bindHost:${NectAdaProto.CONTROL_PORT}")

            while (running.get()) {
                val client = try {
                    server.accept()
                } catch (_: IOException) {
                    if (!running.get()) break
                    continue
                }
                // Security (C-01): NEVER kick an active session before authenticating the incoming client!
                Thread({ handleControlClient(client) }, "NectAdaControlClient").apply {
                    isDaemon = true
                    start()
                }
            }
        } catch (e: IOException) {
            if (running.get()) {
                Log.e(TAG, "Control server error", e)
                LinkStateRepository.update {
                    it.copy(status = LinkStatus.ERROR, statusDetail = "Control port error: ${e.message}")
                }
            }
        }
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

        try {
            socket.tcpNoDelay = true
            socket.soTimeout = HANDSHAKE_TIMEOUT_MS
            val out = BufferedOutputStream(socket.getOutputStream(), 4096)
            val input = BufferedInputStream(socket.getInputStream(), 4096)

            // Reject non-loopback peers if Wi-Fi mode is disabled (defense-in-depth)
            if (!wifiModeEnabled && !remote.isLoopbackAddress) {
                runCatching {
                    NectAdaProto.writeControlFrame(
                        out,
                        ControlMessage.AuthError("Wi-Fi mode is disabled on Android (USB-Only mode active).")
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

            // Step 4: Send AuthOk (contains server mutual proof + device capabilities)
            val authOk = ControlMessage.AuthOk(
                serverProof = NectAdaCrypto.b64Encode(sessionKeys.serverProof()),
                deviceName = "${Build.MANUFACTURER} ${Build.MODEL}".trim(),
                androidApi = Build.VERSION.SDK_INT.toLong(),
                nativeSampleRate = AudioBridge.nativeSampleRate.toLong(),
                nativeBurstFrames = AudioBridge.nativeBurstFrames.toLong(),
                speakerUdpPort = NectAdaProto.MEDIA_SPEAKER_PORT,
                upstreamUdpPort = NectAdaProto.MEDIA_UPSTREAM_PORT
            )
            NectAdaProto.writeControlFrame(out, authOk)

            // Step 5: Switch this socket to AES-256-GCM encrypted framing and install as active session!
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

            // If the same client reconnected cleanly, tear down its stale previous session first.
            if (controlSocket != null) {
                teardownActiveSession(closeControl = true)
            }

            synchronized(controlWriteLock) {
                controlSocket = socket
                controlOut = out
                ctrlTxCipher = txCipher
            }
            synchronized(sessionLock) {
                mediaCipher = newMediaCipher
                activeClientId = initMsg.clientId
                pcControlIsLoopback = remote.isLoopbackAddress
                pcAddress = if (remote.isLoopbackAddress) null else remote
                pcUpstreamUdpPort = NectAdaProto.MEDIA_UPSTREAM_PORT
            }
            signalMicLoop()
            installedAsActive = true

            // Heartbeat watchdog: if PC stops sending encrypted heartbeats for 6s, disconnect & stop Cam/Mic!
            socket.soTimeout = HEARTBEAT_TIMEOUT_MS
            LinkStateRepository.update {
                it.copy(
                    encrypted = true,
                    hostName = initMsg.hostName.take(48),
                    trustedPcCount = trustStore.trustedCount()
                )
            }
            refreshLinkStatus()
            Log.i(TAG, "Authenticated AES-256-GCM session established with '${initMsg.hostName}' (mode=$authMode)")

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
                runCatching { socket.close() }
            }
        }
    }

    private fun handleControlMessage(msg: ControlMessage) {
        when (msg) {
            is ControlMessage.Welcome -> {
                if (msg.upstreamUdpPort in 1..65_535) {
                    pcUpstreamUdpPort = msg.upstreamUdpPort
                }
                LinkStateRepository.update {
                    it.copy(hostName = msg.hostName.take(48))
                }
                refreshLinkStatus()
                Log.i(TAG, "Encrypted Welcome from '${msg.hostName}' (upstream UDP :$pcUpstreamUdpPort)")
            }

            is ControlMessage.ConfigureAudio -> {
                speakerWanted = msg.speakerEnabled
                latencyMode = msg.latencyMode
                speakerGain = msg.speakerGain
                micGain = msg.micGain

                val isUsb = isUsbActive()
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
                    iFrameIntervalSec = if (isUsbActive()) 5 else 2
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

            is ControlMessage.SetOledBlackout -> {
                LinkStateRepository.setOledBlackout(msg.enabled)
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

    private fun runUsbMediaServer() {
        try {
            // Security (C-03): USB Media TCP ALWAYS binds strictly to 127.0.0.1 (never 0.0.0.0)!
            val server = ServerSocket().apply {
                reuseAddress = true
                receiveBufferSize = 256 * 1024
                bind(InetSocketAddress("127.0.0.1", NectAdaProto.MEDIA_SPEAKER_PORT))
            }
            usbServer = server
            Log.i(TAG, "USB Media TCP listening on 127.0.0.1:${NectAdaProto.MEDIA_SPEAKER_PORT}")

            while (running.get()) {
                val client = try {
                    server.accept()
                } catch (_: IOException) {
                    if (!running.get()) break
                    continue
                }
                Thread({ handleUsbMediaClient(client) }, "NectAdaUsbClient").apply {
                    isDaemon = true
                    priority = Thread.MAX_PRIORITY - 1
                    start()
                }
            }
        } catch (e: IOException) {
            if (running.get()) {
                Log.e(TAG, "USB media server error", e)
            }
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
            // Require an active authenticated loopback control session!
            val cipher = mediaCipher
            if (cipher == null || !pcControlIsLoopback || !socket.inetAddress.isLoopbackAddress) {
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
                if (usbSocket != null) {
                    // Reject duplicate/hijack connection while active USB stream is alive
                    return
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
                    val wifiTargetMs = latencyMode.targetBufferMs(isUsb = false)
                    AudioBridge.setTargetBufferMs(wifiTargetMs)
                    LinkStateRepository.update { it.copy(targetBufferMs = wifiTargetMs) }
                    refreshLinkStatus()
                }
            } else {
                runCatching { socket.close() }
            }
        }
    }

    /**
     * Dedicated USB whole-frame video TCP server (`127.0.0.1:49203`, 4-byte LE length prefix).
     * Isolates 1080p keyframes from 4 ms Speaker/Mic/PONG audio on `:49201` with zero lock contention.
     */
    private fun runUsbVideoServer() {
        try {
            // Security (C-03): USB Video TCP ALWAYS binds strictly to 127.0.0.1 (never 0.0.0.0)!
            val server = ServerSocket().apply {
                reuseAddress = true
                bind(InetSocketAddress("127.0.0.1", NectAdaProto.MEDIA_VIDEO_USB_PORT))
            }
            usbVideoServer = server
            Log.i(TAG, "USB Video TCP listening on 127.0.0.1:${NectAdaProto.MEDIA_VIDEO_USB_PORT}")

            while (running.get()) {
                val client = try {
                    server.accept()
                } catch (_: IOException) {
                    if (!running.get()) break
                    continue
                }
                Thread({ handleUsbVideoClient(client) }, "NectAdaUsbVideoClient").apply {
                    isDaemon = true
                    start()
                }
            }
        } catch (e: IOException) {
            if (running.get()) {
                Log.e(TAG, "USB video server error", e)
            }
        }
    }

    private fun handleUsbVideoClient(socket: Socket) {
        val packetBuf = ByteArray(1024)
        val rxPlainBuf = ByteArray(1024)
        val lenBuf = ByteArray(4)
        val rxHeader = NectAdaCrypto.MutableMediaHeader()
        var installed = false
        try {
            // Require an active authenticated loopback control session!
            val cipher = mediaCipher
            if (cipher == null || !pcControlIsLoopback || !socket.inetAddress.isLoopbackAddress) {
                return
            }

            socket.tcpNoDelay = true
            socket.sendBufferSize = 512 * 1024
            socket.receiveBufferSize = 64 * 1024
            socket.soTimeout = 3_000
            val input = BufferedInputStream(socket.getInputStream(), 8 * 1024)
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
                if (usbVideoSocket != null) {
                    // Reject duplicate/hijack connection while active USB video pipe is alive
                    return
                }
                usbVideoSocket = socket
                usbVideoOut = out
                installed = true
            }
            socket.soTimeout = 0

            LinkStateRepository.update { it.copy(usbVideoDedicated = true) }
            refreshLinkStatus()
            Log.i(TAG, "Authenticated dedicated USB video pipe (:49203) connected")

            // Block until peer closes or session tears down (Android -> PC unidirectional video stream).
            while (running.get()) {
                val activeCipher = mediaCipher ?: break
                if (activeCipher !== cipher) break
                val n = NectAdaProto.readTcpVideoPacket(input, packetBuf, lenBuf)
                if (n < 0) break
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

    private fun runUdpMediaReceiver() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        val buf = ByteArray(2048)
        val rxPlainBuf = ByteArray(2048)
        val rxHeader = NectAdaCrypto.MutableMediaHeader()
        val pongBuf = ByteArray(NectAdaProto.MEDIA_HEADER_LEN + NectAdaCrypto.GCM_TAG_LEN)
        val packet = DatagramPacket(buf, buf.size)
        try {
            val socket = DatagramSocket(null).apply {
                reuseAddress = true
                trafficClass = NectAdaProto.DSCP_EF_TOS
                receiveBufferSize = 256 * 1024
                bind(InetSocketAddress("0.0.0.0", NectAdaProto.MEDIA_SPEAKER_PORT))
            }
            udpRecvSocket = socket
            Log.i(TAG, "Wi-Fi Media UDP listening on :${NectAdaProto.MEDIA_SPEAKER_PORT} (AEAD-authenticated)")

            while (running.get()) {
                packet.length = buf.size
                try {
                    socket.receive(packet)
                } catch (_: IOException) {
                    if (!running.get()) break
                    continue
                }

                // Security (C-04): NEVER overwrite pcAddress from UDP!
                // Require an active authenticated Wi-Fi session, matching peer IP, and valid AES-256-GCM tag!
                if (isUsbActive()) continue
                val cipher = mediaCipher ?: continue
                val expectedPc = pcAddress ?: continue
                val addr = packet.address ?: continue
                if (addr != expectedPc) continue
                if (packet.length < NectAdaProto.MEDIA_HEADER_LEN + NectAdaCrypto.GCM_TAG_LEN) continue

                val plainLen = cipher.openInto(buf, packet.length, rxPlainBuf, 0, rxHeader)
                if (plainLen < 0) continue
                handleAuthenticatedMediaPacket(
                    header = rxHeader,
                    payload = rxPlainBuf,
                    payloadLen = plainLen,
                    pongBuf = pongBuf,
                    fromUsb = false,
                    senderAddr = addr
                )
            }
        } catch (e: IOException) {
            if (running.get()) {
                Log.e(TAG, "UDP receiver error", e)
            }
        }
    }

    private fun handleAuthenticatedMediaPacket(
        header: NectAdaCrypto.MutableMediaHeader,
        payload: ByteArray,
        payloadLen: Int,
        pongBuf: ByteArray,
        fromUsb: Boolean,
        senderAddr: InetAddress?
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
                if (fromUsb) {
                    sendUsbMediaPacket(pongBuf, pongLen)
                } else {
                    val target = senderAddr ?: pcAddress
                    if (target != null) {
                        sendUdpAudioPacket(pongBuf, pongLen, target, pcUpstreamUdpPort)
                    }
                }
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

        val usb = isUsbActive()
        val maxChunk = if (usb) {
            if (length <= NectAdaProto.MAX_TCP_SINGLE_VIDEO_PAYLOAD) {
                NectAdaProto.MAX_TCP_SINGLE_VIDEO_PAYLOAD
            } else {
                NectAdaProto.MAX_TCP_SPLIT_VIDEO_PAYLOAD
            }
        } else {
            NectAdaProto.MAX_UDP_VIDEO_PAYLOAD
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

        val emitted = if (usb) {
            NectAdaProto.forEachVideoFragment(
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
        } else {
            val target = pcAddress ?: return
            val port = pcUpstreamUdpPort
            NectAdaProto.forEachVideoFragment(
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
                sendUdpVideoPacket(videoSealBuf, sealedLen, target, port)
            }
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
        } else {
            val target = pcAddress ?: return
            sendUdpAudioPacket(sealedPacket, length, target, pcUpstreamUdpPort)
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
                Log.w(TAG, "USB media send failed", e)
            }
        }
    }

    private fun sendUdpAudioPacket(
        packet: ByteArray,
        length: Int,
        address: InetAddress,
        port: Int
    ) {
        val sock = udpAudioSocket ?: return
        synchronized(udpAudioLock) {
            try {
                udpAudioTxPacket.setData(packet, 0, length)
                udpAudioTxPacket.address = address
                udpAudioTxPacket.port = port
                sock.send(udpAudioTxPacket)
            } catch (e: IOException) {
                if (running.get()) {
                    Log.w(TAG, "UDP audio send failed: ${e.message}")
                }
            }
        }
    }

    private fun sendUdpVideoPacket(
        packet: ByteArray,
        length: Int,
        address: InetAddress,
        port: Int
    ) {
        val sock = udpVideoSocket ?: return
        synchronized(udpVideoLock) {
            try {
                udpVideoTxPacket.setData(packet, 0, length)
                udpVideoTxPacket.address = address
                udpVideoTxPacket.port = port
                sock.send(udpVideoTxPacket)
            } catch (e: IOException) {
                if (running.get()) {
                    Log.w(TAG, "UDP video send failed: ${e.message}")
                }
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
                Log.w(TAG, "Encrypted control send failed: ${e.message}")
            }
        }
    }

    private fun publishTelemetry() {
        if (!running.get()) return

        val batteryPct = cachedBatteryPct
        val tempC = cachedTempC
        val rawFill = AudioBridge.bufferFillMs
        val fillMs = if (rawFill.isFinite()) rawFill else 0f
        val safeTemp = if (tempC.isFinite()) tempC else 0f
        val underruns = AudioBridge.underrunCount
        val overruns = AudioBridge.overrunCount
        val oled = LinkStateRepository.state.value.oledBlackout
        val localIp = cachedLocalIp

        LinkStateRepository.update {
            it.copy(
                localIp = localIp,
                bufferFillMs = fillMs,
                underruns = underruns,
                overruns = overruns,
                batteryPct = batteryPct,
                tempC = safeTemp,
                thermalStatusLabel = cachedThermalLabel,
                bypassChargingHint = cachedBypassChargingHint,
                speakerModeLabel = cachedSpeakerModeLabel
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
        val usb = isUsbActive()
        val hasAuthControl = synchronized(controlWriteLock) { controlOut != null && ctrlTxCipher != null }
        val status = when {
            !running.get() -> LinkStatus.IDLE
            hasAuthControl && (usb || pcControlIsLoopback) -> LinkStatus.USB_LINK
            hasAuthControl && !pcControlIsLoopback -> LinkStatus.WIFI_LINK
            else -> LinkStatus.LISTENING
        }
        val detail = when (status) {
            LinkStatus.USB_LINK -> if (usbVideoOut != null) {
                "AES-256-GCM · USB dual-pipe active"
            } else {
                "AES-256-GCM · USB adb forward active"
            }
            LinkStatus.WIFI_LINK -> "AES-256-GCM · Wi-Fi → ${pcAddress?.hostAddress ?: "PC"}:$pcUpstreamUdpPort"
            LinkStatus.LISTENING -> if (wifiModeEnabled) {
                "Wi-Fi + USB listening on $cachedLocalIp:${NectAdaProto.CONTROL_PORT}"
            } else {
                "USB-Only Safe Mode (127.0.0.1:${NectAdaProto.CONTROL_PORT})"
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

    companion object {
        private const val TAG = "LinkForegroundService"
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
        const val ACTION_SET_WIFI_MODE = "com.nectada.action.SET_WIFI_MODE"
        const val ACTION_ROTATE_PIN = "com.nectada.action.ROTATE_PIN"
        const val ACTION_UNPAIR_ALL = "com.nectada.action.UNPAIR_ALL"
        const val EXTRA_WIFI_ENABLED = "extra_wifi_enabled"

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
