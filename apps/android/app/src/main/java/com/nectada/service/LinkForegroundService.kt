package com.nectada.service

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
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
import com.nectada.MainActivity
import com.nectada.R
import com.nectada.audio.AudioBridge
import com.nectada.camera.CameraStreamConfig
import com.nectada.camera.LowLatencyCamera
import com.nectada.net.ControlMessage
import com.nectada.net.LatencyMode
import com.nectada.net.NectAdaProto
import com.nectada.net.NetworkInfo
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
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.locks.LockSupport

/**
 * Core background bridge hosting:
 * - mDNS advertisement (`_nectada._tcp.` :49200)
 * - Control TCP server (:49200, 4-byte LE JSON framing)
 * - USB Media TCP server (:49201, 2-byte LE framing, TCP_NODELAY)
 * - Wi-Fi Media UDP receiver (:49201) & upstream sender (-> :49202, DSCP EF 0xB8)
 * - Oboe speaker/mic lifecycle & Camera2 zero-copy encoder routing
 */
class LinkForegroundService : Service() {

    private val running = AtomicBoolean(false)
    private val usbLock = Any()
    private val controlWriteLock = Any()
    private val udpSendLock = Any()

    @Volatile
    private var controlServer: ServerSocket? = null

    @Volatile
    private var controlSocket: Socket? = null

    @Volatile
    private var controlOut: OutputStream? = null

    @Volatile
    private var usbServer: ServerSocket? = null

    @Volatile
    private var usbSocket: Socket? = null

    @Volatile
    private var usbOut: OutputStream? = null

    @Volatile
    private var udpRecvSocket: DatagramSocket? = null

    @Volatile
    private var udpSendSocket: DatagramSocket? = null

    @Volatile
    private var pcAddress: InetAddress? = null

    @Volatile
    private var pcUpstreamUdpPort: Int = NectAdaProto.MEDIA_UPSTREAM_PORT

    @Volatile
    private var pcControlIsLoopback: Boolean = false

    @Volatile
    private var speakerWanted: Boolean = true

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

    private var currentCameraConfig: CameraStreamConfig = CameraStreamConfig()

    private val micSeq = NectAdaProto.SeqCounter()
    private val videoSeq = NectAdaProto.SeqCounter()
    private val videoFrameId = AtomicInteger(0)

    private var nsdManager: NsdManager? = null
    private var nsdListener: NsdManager.RegistrationListener? = null
    private var wifiLock: WifiManager.WifiLock? = null
    private var wakeLock: PowerManager.WakeLock? = null

    private var controlThread: Thread? = null
    private var usbThread: Thread? = null
    private var udpThread: Thread? = null
    private var micThread: Thread? = null
    private var telemetryScheduler: ScheduledExecutorService? = null
    private var camera: LowLatencyCamera? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        ensureNotificationChannel(this)
        camera = LowLatencyCamera(
            context = applicationContext,
            onAccessUnit = { annexB, tsUs, isKey, isHevc ->
                sendVideoFrame(annexB, tsUs, isKey, isHevc)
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
                return START_STICKY
            }
        }

        promoteToForeground()
        if (running.compareAndSet(false, true)) {
            startBridge()
        }
        return START_STICKY
    }

    override fun onDestroy() {
        stopBridge()
        super.onDestroy()
    }

    private fun promoteToForeground() {
        val notification = buildNotification("Listening on :${NectAdaProto.CONTROL_PORT}")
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
        val localIp = NetworkInfo.getLocalIpv4Address()
        acquireLocks()
        registerMdns()

        AudioBridge.resetStats()
        AudioBridge.setSpeakerGain(speakerGain)
        AudioBridge.setMicGain(micGain)
        val initialTarget = latencyMode.targetBufferMs(isUsb = false)
        val speakerOk = AudioBridge.startSpeaker(initialTarget)

        LinkStateRepository.update {
            it.copy(
                serviceRunning = true,
                status = LinkStatus.LISTENING,
                localIp = localIp,
                speakerEnabled = speakerOk,
                speakerModeLabel = AudioBridge.speakerModeLabel,
                targetBufferMs = initialTarget,
                statusDetail = if (speakerOk) {
                    "Listening on $localIp:${NectAdaProto.CONTROL_PORT}"
                } else {
                    "Audio engine unavailable; listening on :${NectAdaProto.CONTROL_PORT}"
                }
            )
        }

        udpSendSocket = runCatching {
            DatagramSocket().apply {
                trafficClass = NectAdaProto.DSCP_EF_TOS
                sendBufferSize = 256 * 1024
            }
        }.onFailure {
            Log.e(TAG, "Failed to open UDP sender socket", it)
        }.getOrNull()

        controlThread = Thread(::runControlServer, "NectAdaControl").apply { start() }
        usbThread = Thread(::runUsbMediaServer, "NectAdaUsbMedia").apply {
            priority = Thread.MAX_PRIORITY - 1
            start()
        }
        udpThread = Thread(::runUdpMediaReceiver, "NectAdaUdpMedia").apply {
            priority = Thread.MAX_PRIORITY - 1
            start()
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

        telemetryScheduler?.shutdownNow()
        telemetryScheduler = null

        unregisterMdns()
        camera?.stop()
        AudioBridge.stopMic()
        AudioBridge.stopSpeaker()

        runCatching { controlServer?.close() }
        closeActiveControl()
        runCatching { usbServer?.close() }
        closeActiveUsb()
        runCatching { udpRecvSocket?.close() }
        runCatching { udpSendSocket?.close() }
        udpRecvSocket = null
        udpSendSocket = null
        controlServer = null
        usbServer = null
        pcAddress = null

        listOf(controlThread, usbThread, udpThread, micThread).forEach { t ->
            if (t != null && t !== Thread.currentThread()) {
                runCatching { t.join(350L) }
            }
        }
        controlThread = null
        usbThread = null
        udpThread = null
        micThread = null

        releaseLocks()

        LinkStateRepository.update {
            it.copy(
                serviceRunning = false,
                status = LinkStatus.IDLE,
                mdnsActive = false,
                hostName = null,
                speakerEnabled = false,
                micEnabled = false,
                cameraEnabled = false,
                speakerModeLabel = "AAUDIO STANDBY",
                cameraLabel = "1080P30 · OFF",
                bufferFillMs = 0f,
                statusDetail = "Stopped"
            )
        }
    }

    @SuppressLint("WakelockTimeout")
    private fun acquireLocks() {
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
    }

    private fun runControlServer() {
        try {
            val server = ServerSocket().apply {
                reuseAddress = true
                bind(InetSocketAddress("0.0.0.0", NectAdaProto.CONTROL_PORT))
            }
            controlServer = server
            Log.i(TAG, "Control TCP listening on :${NectAdaProto.CONTROL_PORT}")

            while (running.get()) {
                val client = try {
                    server.accept()
                } catch (_: IOException) {
                    if (!running.get()) break
                    continue
                }
                closeActiveControl()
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

    private fun handleControlClient(socket: Socket) {
        try {
            socket.tcpNoDelay = true
            socket.soTimeout = 0
            val out = BufferedOutputStream(socket.getOutputStream(), 4096)
            val input = BufferedInputStream(socket.getInputStream(), 4096)

            synchronized(controlWriteLock) {
                controlSocket = socket
                controlOut = out
            }

            val remote = socket.inetAddress
            pcControlIsLoopback = remote.isLoopbackAddress
            if (!remote.isLoopbackAddress) {
                pcAddress = remote
            }

            // Send Hello immediately with real hardware audio capabilities.
            val hello = ControlMessage.Hello(
                protocolVersion = NectAdaProto.PROTOCOL_VERSION,
                deviceName = "${Build.MANUFACTURER} ${Build.MODEL}".trim(),
                androidApi = Build.VERSION.SDK_INT.toLong(),
                nativeSampleRate = AudioBridge.nativeSampleRate.toLong(),
                nativeBurstFrames = AudioBridge.nativeBurstFrames.toLong()
            )
            sendControlMessage(hello)

            refreshLinkStatus()
            while (running.get()) {
                val msg = NectAdaProto.readControlFrame(input) ?: break
                handleControlMessage(msg)
            }
        } catch (e: IOException) {
            if (running.get()) {
                Log.i(TAG, "Control client disconnected: ${e.message}")
            }
        } finally {
            synchronized(controlWriteLock) {
                if (controlSocket === socket) {
                    runCatching { controlOut?.close() }
                    runCatching { controlSocket?.close() }
                    controlOut = null
                    controlSocket = null
                    pcControlIsLoopback = false
                } else {
                    runCatching { socket.close() }
                }
            }
            if (running.get()) {
                refreshLinkStatus()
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
                    it.copy(hostName = msg.hostName)
                }
                refreshLinkStatus()
                Log.i(TAG, "Connected to host '${msg.hostName}' (upstream UDP :$pcUpstreamUdpPort)")
            }

            is ControlMessage.ConfigureAudio -> {
                speakerWanted = msg.speakerEnabled
                micWanted = msg.micEnabled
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

                val micActive = if (micWanted) {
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

                LinkStateRepository.update {
                    it.copy(
                        speakerEnabled = speakerActive,
                        micEnabled = micActive,
                        latencyMode = latencyMode,
                        targetBufferMs = targetMs,
                        speakerModeLabel = AudioBridge.speakerModeLabel,
                        statusDetail = if (micWanted && !micActive) {
                            "Mic permission required on phone"
                        } else {
                            it.statusDetail
                        }
                    )
                }
            }

            is ControlMessage.ConfigureCamera -> {
                cameraWanted = msg.enabled
                val config = CameraStreamConfig(
                    width = msg.width.toInt().coerceIn(320, 3840),
                    height = msg.height.toInt().coerceIn(240, 2160),
                    fps = msg.fps.toInt().coerceIn(15, 60),
                    preset = msg.preset,
                    codec = msg.codec,
                    lens = msg.lens,
                    torch = msg.torch,
                    lockAeAf = msg.lockAeAf
                )
                currentCameraConfig = config

                if (msg.enabled) {
                    if (ServicePermissions.hasCamera(this)) {
                        camera?.configure(config)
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
                    camera?.stop()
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
                // Keepalive acknowledged implicitly on TCP stream.
            }

            is ControlMessage.Hello, is ControlMessage.PhoneTelemetry -> Unit
        }
    }

    private fun runUsbMediaServer() {
        try {
            val server = ServerSocket().apply {
                reuseAddress = true
                receiveBufferSize = 256 * 1024
                bind(InetSocketAddress("0.0.0.0", NectAdaProto.MEDIA_SPEAKER_PORT))
            }
            usbServer = server
            Log.i(TAG, "USB Media TCP listening on :${NectAdaProto.MEDIA_SPEAKER_PORT}")

            while (running.get()) {
                val client = try {
                    server.accept()
                } catch (_: IOException) {
                    if (!running.get()) break
                    continue
                }
                closeActiveUsb()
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
        val packetBuf = ByteArray(8192)
        try {
            socket.tcpNoDelay = true
            socket.sendBufferSize = 256 * 1024
            socket.receiveBufferSize = 256 * 1024
            val input = BufferedInputStream(socket.getInputStream(), 16 * 1024)
            val out = BufferedOutputStream(socket.getOutputStream(), 64 * 1024)

            synchronized(usbLock) {
                usbSocket = socket
                usbOut = out
            }

            // Re-tune Oboe target buffer down for low-jitter USB transport.
            val usbTargetMs = latencyMode.targetBufferMs(isUsb = true)
            AudioBridge.setTargetBufferMs(usbTargetMs)
            LinkStateRepository.update { it.copy(targetBufferMs = usbTargetMs) }
            refreshLinkStatus()
            Log.i(TAG, "USB media stream connected")

            while (running.get()) {
                val len = NectAdaProto.readTcpMediaPacket(input, packetBuf)
                if (len < 0) break
                if (len < NectAdaProto.MEDIA_HEADER_LEN) continue
                handleIncomingMediaPacket(packetBuf, len, fromUsb = true, senderAddr = null)
            }
        } catch (e: IOException) {
            if (running.get()) {
                Log.i(TAG, "USB media stream disconnected: ${e.message}")
            }
        } finally {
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
        }
    }

    private fun runUdpMediaReceiver() {
        val buf = ByteArray(2048)
        val packet = DatagramPacket(buf, buf.size)
        try {
            val socket = DatagramSocket(null).apply {
                reuseAddress = true
                trafficClass = NectAdaProto.DSCP_EF_TOS
                receiveBufferSize = 256 * 1024
                bind(InetSocketAddress("0.0.0.0", NectAdaProto.MEDIA_SPEAKER_PORT))
            }
            udpRecvSocket = socket
            Log.i(TAG, "Wi-Fi Media UDP listening on :${NectAdaProto.MEDIA_SPEAKER_PORT}")

            while (running.get()) {
                packet.length = buf.size
                try {
                    socket.receive(packet)
                } catch (_: IOException) {
                    if (!running.get()) break
                    continue
                }

                val addr = packet.address
                if (addr != null && !addr.isLoopbackAddress && pcAddress != addr) {
                    pcAddress = addr
                    if (!isUsbActive()) {
                        refreshLinkStatus()
                    }
                }
                if (packet.length >= NectAdaProto.MEDIA_HEADER_LEN) {
                    handleIncomingMediaPacket(buf, packet.length, fromUsb = false, senderAddr = addr)
                }
            }
        } catch (e: IOException) {
            if (running.get()) {
                Log.e(TAG, "UDP receiver error", e)
            }
        }
    }

    private fun handleIncomingMediaPacket(
        buf: ByteArray,
        length: Int,
        fromUsb: Boolean,
        senderAddr: InetAddress?
    ) {
        val header = NectAdaProto.MediaHeader.decode(buf, 0, length) ?: return
        when (header.streamId) {
            NectAdaProto.StreamId.SPEAKER_PCM -> {
                if (!speakerWanted) return
                val payloadLen = length - NectAdaProto.MEDIA_HEADER_LEN
                if (payloadLen <= 0) return
                val is24Bit = (header.flags and NectAdaProto.Flags.PCM_24BIT) != 0
                val isStereo = (header.flags and NectAdaProto.Flags.STEREO) != 0
                AudioBridge.pushSpeakerPcm(
                    data = buf,
                    offset = NectAdaProto.MEDIA_HEADER_LEN,
                    length = payloadLen,
                    is24Bit = is24Bit,
                    isStereo = isStereo
                )
            }

            NectAdaProto.StreamId.PING -> {
                // Immediately echo exact seq & timestamp_us as Pong for microsecond RTT measurement.
                val pong = NectAdaProto.MediaHeader(
                    streamId = NectAdaProto.StreamId.PONG,
                    flags = 0,
                    seq = header.seq,
                    timestampUs = header.timestampUs
                ).toBytes()
                if (fromUsb) {
                    sendUsbMediaPacket(pong)
                } else {
                    val target = senderAddr ?: pcAddress
                    if (target != null) {
                        sendUdpMediaPacket(pong, target, pcUpstreamUdpPort)
                    }
                }
            }

            else -> Unit
        }
    }

    private fun runMicCaptureLoop() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        val pcmBuf = ByteArray(NectAdaProto.AUDIO_FRAME_SAMPLES * 2 * 2) // max stereo 16-bit
        val monoPacket = ByteArray(NectAdaProto.MEDIA_HEADER_LEN + NectAdaProto.AUDIO_FRAME_SAMPLES * 2)
        val stereoPacket = ByteArray(NectAdaProto.MEDIA_HEADER_LEN + NectAdaProto.AUDIO_FRAME_SAMPLES * 4)

        while (running.get()) {
            if (!micWanted) {
                LockSupport.parkNanos(5_000_000L)
                continue
            }

            val framesRead = AudioBridge.readMicPcm(pcmBuf, NectAdaProto.AUDIO_FRAME_SAMPLES)
            if (framesRead <= 0) {
                LockSupport.parkNanos(500_000L)
                continue
            }

            val ch = AudioBridge.micChannels.coerceIn(1, 2)
            val payloadBytes = framesRead * ch * 2
            val isStereo = (ch == 2)
            val flags = if (isStereo) NectAdaProto.Flags.STEREO else 0

            val pkt = if (framesRead == NectAdaProto.AUDIO_FRAME_SAMPLES && !isStereo) {
                monoPacket
            } else if (framesRead == NectAdaProto.AUDIO_FRAME_SAMPLES && isStereo) {
                stereoPacket
            } else {
                ByteArray(NectAdaProto.MEDIA_HEADER_LEN + payloadBytes)
            }

            NectAdaProto.MediaHeader(
                streamId = NectAdaProto.StreamId.MIC_PCM,
                flags = flags,
                seq = micSeq.next(),
                timestampUs = System.nanoTime() / 1000L
            ).encodeInto(pkt, 0)
            System.arraycopy(pcmBuf, 0, pkt, NectAdaProto.MEDIA_HEADER_LEN, payloadBytes)

            sendUpstreamMediaPacket(pkt)
        }
    }

    private fun sendVideoFrame(
        annexB: ByteArray,
        timestampUs: Long,
        isKeyframe: Boolean,
        isHevc: Boolean
    ) {
        if (!running.get() || annexB.isEmpty()) return
        val usb = isUsbActive()
        val maxChunk = if (usb) {
            if (annexB.size <= NectAdaProto.MAX_TCP_SINGLE_VIDEO_PAYLOAD) {
                NectAdaProto.MAX_TCP_SINGLE_VIDEO_PAYLOAD
            } else {
                NectAdaProto.MAX_TCP_SPLIT_VIDEO_PAYLOAD
            }
        } else {
            NectAdaProto.MAX_UDP_VIDEO_PAYLOAD
        }

        val fid = videoFrameId.getAndIncrement() and 0xFFFF
        val packets = NectAdaProto.fragmentVideoFrame(
            frameId = fid,
            seqCounter = videoSeq,
            timestampUs = timestampUs,
            isKeyframe = isKeyframe,
            isHevc = isHevc,
            annexB = annexB,
            maxChunk = maxChunk
        )
        if (packets.isEmpty()) {
            Log.w(TAG, "Dropped oversized video frame (${annexB.size} B, maxChunk=$maxChunk)")
            return
        }

        if (usb) {
            for (pkt in packets) {
                sendUsbMediaPacket(pkt)
            }
        } else {
            val target = pcAddress ?: return
            val port = pcUpstreamUdpPort
            for (pkt in packets) {
                sendUdpMediaPacket(pkt, target, port)
            }
        }
    }

    private fun sendUpstreamMediaPacket(packet: ByteArray) {
        if (isUsbActive()) {
            sendUsbMediaPacket(packet)
        } else {
            val target = pcAddress ?: return
            sendUdpMediaPacket(packet, target, pcUpstreamUdpPort)
        }
    }

    private fun sendUsbMediaPacket(packet: ByteArray) {
        synchronized(usbLock) {
            val out = usbOut ?: return
            try {
                NectAdaProto.writeTcpMediaPacket(out, packet)
            } catch (e: IOException) {
                Log.w(TAG, "USB media send failed", e)
            }
        }
    }

    private fun sendUdpMediaPacket(packet: ByteArray, address: InetAddress, port: Int) {
        val sock = udpSendSocket ?: return
        synchronized(udpSendLock) {
            try {
                sock.send(DatagramPacket(packet, packet.size, address, port))
            } catch (e: IOException) {
                if (running.get()) {
                    Log.w(TAG, "UDP send failed: ${e.message}")
                }
            }
        }
    }

    private fun sendControlMessage(msg: ControlMessage) {
        synchronized(controlWriteLock) {
            val out = controlOut ?: return
            try {
                NectAdaProto.writeControlFrame(out, msg)
            } catch (e: IOException) {
                Log.w(TAG, "Control send failed: ${e.message}")
            }
        }
    }

    private fun publishTelemetry() {
        if (!running.get()) return

        val (batteryPct, tempC) = readBatteryTelemetry()
        val rawFill = AudioBridge.bufferFillMs
        val fillMs = if (rawFill.isFinite()) rawFill else 0f
        val safeTemp = if (tempC.isFinite()) tempC else 0f
        val underruns = AudioBridge.underrunCount
        val overruns = AudioBridge.overrunCount
        val oled = LinkStateRepository.state.value.oledBlackout
        val localIp = NetworkInfo.getLocalIpv4Address()

        LinkStateRepository.update {
            it.copy(
                localIp = localIp,
                bufferFillMs = fillMs,
                underruns = underruns,
                overruns = overruns,
                batteryPct = batteryPct,
                tempC = safeTemp,
                speakerModeLabel = AudioBridge.speakerModeLabel
            )
        }

        if (controlOut != null) {
            sendControlMessage(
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

    private fun readBatteryTelemetry(): Pair<Int, Float> {
        return try {
            val batteryIntent = registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
            val level = batteryIntent?.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) ?: -1
            val scale = batteryIntent?.getIntExtra(BatteryManager.EXTRA_SCALE, -1) ?: -1
            val pct = if (level >= 0 && scale > 0) {
                ((level * 100f) / scale).toInt().coerceIn(0, 100)
            } else {
                100
            }
            val tempTenths = batteryIntent?.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0) ?: 0
            Pair(pct, tempTenths / 10f)
        } catch (_: Exception) {
            Pair(100, 0f)
        }
    }

    private fun isUsbActive(): Boolean {
        return synchronized(usbLock) { usbOut != null }
    }

    private fun refreshLinkStatus() {
        val usb = isUsbActive()
        val hasControl = synchronized(controlWriteLock) { controlOut != null }
        val status = when {
            !running.get() -> LinkStatus.IDLE
            usb -> LinkStatus.USB_LINK
            hasControl && !pcControlIsLoopback -> LinkStatus.WIFI_LINK
            hasControl && pcControlIsLoopback -> LinkStatus.USB_LINK
            pcAddress != null -> LinkStatus.WIFI_LINK
            else -> LinkStatus.LISTENING
        }
        val detail = when (status) {
            LinkStatus.USB_LINK -> "USB adb forward active"
            LinkStatus.WIFI_LINK -> "Wi-Fi UDP → ${pcAddress?.hostAddress ?: "PC"}:$pcUpstreamUdpPort"
            LinkStatus.LISTENING -> "Listening on ${NetworkInfo.getLocalIpv4Address()}:${NectAdaProto.CONTROL_PORT}"
            LinkStatus.ERROR -> "Link error"
            LinkStatus.IDLE -> "Idle"
        }

        LinkStateRepository.update {
            it.copy(status = status, statusDetail = detail)
        }
        updateNotification(detail)
    }

    private fun closeActiveControl() {
        synchronized(controlWriteLock) {
            runCatching { controlOut?.close() }
            runCatching { controlSocket?.close() }
            controlOut = null
            controlSocket = null
        }
        pcControlIsLoopback = false
    }

    private fun closeActiveUsb() {
        synchronized(usbLock) {
            runCatching { usbOut?.close() }
            runCatching { usbSocket?.close() }
            usbOut = null
            usbSocket = null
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
        const val CHANNEL_ID = "nectada_link_channel"
        private const val NOTIFICATION_ID = 49200
        const val ACTION_START = "com.nectada.action.START"
        const val ACTION_STOP = "com.nectada.action.STOP"
        const val ACTION_TOGGLE_BLACKOUT = "com.nectada.action.TOGGLE_BLACKOUT"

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
