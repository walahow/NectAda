package com.nectada.camera

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Rect
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.util.Range
import android.util.Size
import android.view.Surface
import com.nectada.net.CameraLens
import com.nectada.net.VideoCodec
import com.nectada.net.VideoPreset
import java.util.concurrent.Executor
import kotlin.math.abs

data class CameraStreamConfig(
    val width: Int = 1920,
    val height: Int = 1080,
    val fps: Int = 30,
    val preset: VideoPreset = VideoPreset.BALANCED,
    val codec: VideoCodec = VideoCodec.H264,
    val lens: CameraLens = CameraLens.BACK_MAIN,
    val torch: Boolean = false,
    val lockAeAf: Boolean = false
)

/**
 * Zero-copy Camera2 -> MediaCodec Surface hardware encoder pipeline.
 * Produces Annex-B H.264/HEVC access units with cached SPS/PPS/VPS prepended on every IDR frame.
 */
class LowLatencyCamera(
    context: Context,
    private val onAccessUnit: (annexB: ByteArray, timestampUs: Long, isKeyframe: Boolean, isHevc: Boolean) -> Unit,
    private val onError: (String) -> Unit
) {
    private val cameraManager = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
    private val lock = Any()

    private var cameraThread: HandlerThread? = null
    private var cameraHandler: Handler? = null
    private var encoderThread: Thread? = null

    @Volatile
    private var running = false

    private var currentConfig: CameraStreamConfig? = null
    private var cameraDevice: CameraDevice? = null
    private var captureSession: CameraCaptureSession? = null
    private var captureBuilder: CaptureRequest.Builder? = null
    private var codec: MediaCodec? = null
    private var inputSurface: Surface? = null
    private var hasFlash = false
    private var isHevcActive = false

    @Volatile
    private var codecConfigBytes: ByteArray? = null

    fun isRunning(): Boolean = running

    fun configure(config: CameraStreamConfig) {
        synchronized(lock) {
            val prev = currentConfig
            if (running && prev != null &&
                prev.width == config.width &&
                prev.height == config.height &&
                prev.fps == config.fps &&
                prev.codec == config.codec &&
                prev.lens == config.lens
            ) {
                // Fast path: adjust bitrate / torch / AE-AF without tearing down Camera2.
                if (prev.preset != config.preset) {
                    applyBitrateLocked(config.preset)
                }
                if (prev.torch != config.torch || prev.lockAeAf != config.lockAeAf) {
                    applyCaptureControlsLocked(config.torch, config.lockAeAf)
                }
                currentConfig = config
                return
            }
            stopLocked()
            startLocked(config)
        }
    }

    fun requestKeyframe() {
        synchronized(lock) {
            val enc = codec ?: return
            if (!running) return
            try {
                val bundle = Bundle().apply {
                    putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
                }
                enc.setParameters(bundle)
            } catch (e: IllegalStateException) {
                Log.w(TAG, "requestKeyframe ignored: encoder not active", e)
            }
        }
    }

    fun stop() {
        synchronized(lock) {
            stopLocked()
        }
    }

    private fun startLocked(config: CameraStreamConfig) {
        val cameraId = selectCameraId(config.lens)
        if (cameraId == null) {
            onError("No suitable camera found for lens=${config.lens}")
            return
        }

        val chars = try {
            cameraManager.getCameraCharacteristics(cameraId)
        } catch (e: Exception) {
            Log.e(TAG, "Failed to query camera characteristics for $cameraId", e)
            onError("Camera query failed: ${e.message}")
            return
        }
        hasFlash = chars.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true
        val chosenSize = selectVideoSize(chars, config.width, config.height)
        val fpsRange = selectFpsRange(chars, config.fps)

        val encoder = createEncoder(chosenSize.width, chosenSize.height, config)
        if (encoder == null) {
            onError("Hardware ${config.codec} encoder unavailable")
            return
        }

        val surface = try {
            encoder.createInputSurface()
        } catch (e: Exception) {
            Log.e(TAG, "Failed to create MediaCodec input Surface", e)
            runCatching { encoder.release() }
            onError("Encoder input Surface creation failed")
            return
        }

        codec = encoder
        inputSurface = surface
        codecConfigBytes = null
        isHevcActive = (config.codec == VideoCodec.HEVC)
        currentConfig = config.copy(width = chosenSize.width, height = chosenSize.height)
        running = true

        val thread = HandlerThread("NectAdaCamera2").also { it.start() }
        val handler = Handler(thread.looper)
        cameraThread = thread
        cameraHandler = handler

        try {
            encoder.start()
        } catch (e: Exception) {
            Log.e(TAG, "Failed to start MediaCodec", e)
            stopLocked()
            onError("Encoder start failed: ${e.message}")
            return
        }

        encoderThread = Thread({ drainEncoderLoop(encoder) }, "NectAdaEncoderDrain").apply {
            priority = Thread.MAX_PRIORITY - 1
            start()
        }

        openCameraDevice(cameraId, surface, fpsRange, config, handler)
    }

    private fun createEncoder(width: Int, height: Int, config: CameraStreamConfig): MediaCodec? {
        val mime = config.codec.mimeType
        // Try Baseline Profile + CBR first for H.264 (guarantees max_num_reorder_frames=0 in SPS
        // so Windows/MediaTek decoders never hold B-frame reorder buffers), then safe fallbacks.
        val attempts = if (config.codec == VideoCodec.H264) {
            listOf(
                Pair(MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR, true),
                Pair(-1, true),
                Pair(MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR, false),
                Pair(-1, false)
            )
        } else {
            listOf(
                Pair(MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR, false),
                Pair(-1, false)
            )
        }
        for ((bitrateMode, forceBaseline) in attempts) {
            var mc: MediaCodec? = null
            try {
                mc = MediaCodec.createEncoderByType(mime)
                val format = MediaFormat.createVideoFormat(mime, width, height).apply {
                    setInteger(
                        MediaFormat.KEY_COLOR_FORMAT,
                        MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface
                    )
                    setInteger(MediaFormat.KEY_BIT_RATE, config.preset.bitrateBps)
                    setInteger(MediaFormat.KEY_FRAME_RATE, config.fps)
                    setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
                    setInteger(MediaFormat.KEY_PRIORITY, 0)
                    setInteger(MediaFormat.KEY_OPERATING_RATE, config.fps)
                    // 1-frame encoder pipeline depth (prevents MediaTek C2 lookahead buffering).
                    setInteger(MediaFormat.KEY_LATENCY, 1)
                    if (forceBaseline) {
                        setInteger(
                            MediaFormat.KEY_PROFILE,
                            MediaCodecInfo.CodecProfileLevel.AVCProfileBaseline
                        )
                        setInteger(
                            MediaFormat.KEY_LEVEL,
                            MediaCodecInfo.CodecProfileLevel.AVCLevel41
                        )
                    }
                    if (bitrateMode >= 0) {
                        setInteger(MediaFormat.KEY_BITRATE_MODE, bitrateMode)
                    }
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                        setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
                    }
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                        setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                    }
                }
                mc.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                Log.i(
                    TAG,
                    "Configured $mime ${width}x${height}@${config.fps} " +
                        "bitrate=${config.preset.bitrateBps} mode=$bitrateMode baseline=$forceBaseline"
                )
                return mc
            } catch (e: Exception) {
                Log.w(TAG, "Encoder configure failed for $mime mode=$bitrateMode baseline=$forceBaseline", e)
                runCatching { mc?.release() }
            }
        }
        return null
    }

    @SuppressLint("MissingPermission")
    private fun openCameraDevice(
        cameraId: String,
        surface: Surface,
        fpsRange: Range<Int>,
        config: CameraStreamConfig,
        handler: Handler
    ) {
        try {
            cameraManager.openCamera(
                cameraId,
                object : CameraDevice.StateCallback() {
                    override fun onOpened(device: CameraDevice) {
                        synchronized(lock) {
                            if (!running) {
                                device.close()
                                return
                            }
                            cameraDevice = device
                            createCaptureSessionLocked(device, surface, fpsRange, config, handler)
                        }
                    }

                    override fun onDisconnected(device: CameraDevice) {
                        Log.w(TAG, "Camera disconnected: $cameraId")
                        device.close()
                        stop()
                        onError("Camera disconnected")
                    }

                    override fun onError(device: CameraDevice, error: Int) {
                        Log.e(TAG, "Camera error $error on $cameraId")
                        device.close()
                        stop()
                        onError("Camera error code $error")
                    }
                },
                handler
            )
        } catch (e: SecurityException) {
            Log.e(TAG, "Missing CAMERA permission", e)
            stopLocked()
            onError("Camera permission not granted")
        } catch (e: Exception) {
            Log.e(TAG, "openCamera failed", e)
            stopLocked()
            onError("Failed to open camera: ${e.message}")
        }
    }

    private fun createCaptureSessionLocked(
        device: CameraDevice,
        surface: Surface,
        fpsRange: Range<Int>,
        config: CameraStreamConfig,
        handler: Handler
    ) {
        val stateCb = object : CameraCaptureSession.StateCallback() {
            override fun onConfigured(session: CameraCaptureSession) {
                synchronized(lock) {
                    if (!running) {
                        session.close()
                        return
                    }
                    captureSession = session
                    try {
                        val builder = device.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                            addTarget(surface)
                            set(CaptureRequest.CONTROL_MODE, CaptureRequest.CONTROL_MODE_AUTO)
                            set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, fpsRange)
                            applyControlsToBuilder(this, config.torch, config.lockAeAf)
                        }
                        captureBuilder = builder
                        session.setRepeatingRequest(builder.build(), null, handler)
                        if (config.lockAeAf) {
                            triggerAfLockLocked(session, builder, handler)
                        }
                        Log.i(TAG, "Camera2 repeating capture active (${fpsRange.lower}-${fpsRange.upper} fps)")
                    } catch (e: Exception) {
                        Log.e(TAG, "Failed to start repeating request", e)
                        onError("Camera preview request failed")
                    }
                }
            }

            override fun onConfigureFailed(session: CameraCaptureSession) {
                Log.e(TAG, "CameraCaptureSession configuration failed")
                onError("Camera session configuration failed")
            }
        }

        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                val executor = Executor { cmd -> handler.post(cmd) }
                val sessionConfig = SessionConfiguration(
                    SessionConfiguration.SESSION_REGULAR,
                    listOf(OutputConfiguration(surface)),
                    executor,
                    stateCb
                )
                device.createCaptureSession(sessionConfig)
            } else {
                @Suppress("DEPRECATION")
                device.createCaptureSession(listOf(surface), stateCb, handler)
            }
        } catch (e: Exception) {
            Log.e(TAG, "createCaptureSession failed", e)
            onError("Camera session creation failed: ${e.message}")
        }
    }

    private fun applyControlsToBuilder(
        builder: CaptureRequest.Builder,
        torch: Boolean,
        lockAeAf: Boolean
    ) {
        if (hasFlash) {
            builder.set(
                CaptureRequest.FLASH_MODE,
                if (torch) CaptureRequest.FLASH_MODE_TORCH else CaptureRequest.FLASH_MODE_OFF
            )
        }
        builder.set(CaptureRequest.CONTROL_AE_LOCK, lockAeAf)
        builder.set(CaptureRequest.CONTROL_AWB_LOCK, lockAeAf)
        builder.set(
            CaptureRequest.CONTROL_AF_MODE,
            if (lockAeAf) {
                CaptureRequest.CONTROL_AF_MODE_AUTO
            } else {
                CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO
            }
        )
    }

    private fun triggerAfLockLocked(
        session: CameraCaptureSession,
        builder: CaptureRequest.Builder,
        handler: Handler
    ) {
        try {
            builder.set(CaptureRequest.CONTROL_AF_TRIGGER, CaptureRequest.CONTROL_AF_TRIGGER_START)
            session.capture(builder.build(), null, handler)
            builder.set(CaptureRequest.CONTROL_AF_TRIGGER, CaptureRequest.CONTROL_AF_TRIGGER_IDLE)
        } catch (e: Exception) {
            Log.w(TAG, "AF lock trigger ignored", e)
        }
    }

    private fun applyBitrateLocked(preset: VideoPreset) {
        val enc = codec ?: return
        try {
            val bundle = Bundle().apply {
                putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, preset.bitrateBps)
            }
            enc.setParameters(bundle)
            Log.i(TAG, "Updated bitrate to ${preset.bitrateBps} bps")
        } catch (e: IllegalStateException) {
            Log.w(TAG, "Failed to update bitrate", e)
        }
    }

    private fun applyCaptureControlsLocked(torch: Boolean, lockAeAf: Boolean) {
        val session = captureSession ?: return
        val builder = captureBuilder ?: return
        val handler = cameraHandler ?: return
        try {
            applyControlsToBuilder(builder, torch, lockAeAf)
            session.setRepeatingRequest(builder.build(), null, handler)
            if (lockAeAf) {
                triggerAfLockLocked(session, builder, handler)
            }
        } catch (e: Exception) {
            Log.w(TAG, "Failed to update capture controls", e)
        }
    }

    private fun drainEncoderLoop(encoder: MediaCodec) {
        val info = MediaCodec.BufferInfo()
        while (running) {
            val outIdx = try {
                encoder.dequeueOutputBuffer(info, 10_000L)
            } catch (e: IllegalStateException) {
                if (running) Log.w(TAG, "Encoder dequeue failed", e)
                break
            }

            when {
                outIdx == MediaCodec.INFO_TRY_AGAIN_LATER -> Unit
                outIdx == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                    Log.i(TAG, "Encoder output format: ${encoder.outputFormat}")
                }
                outIdx >= 0 -> {
                    try {
                        val buf = encoder.getOutputBuffer(outIdx)
                        if (buf != null && info.size > 0) {
                            buf.position(info.offset)
                            buf.limit(info.offset + info.size)
                            val bytes = ByteArray(info.size)
                            buf.get(bytes)

                            val isConfig = (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0
                            val isKey = (info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0

                            if (isConfig) {
                                codecConfigBytes = bytes
                            } else {
                                val accessUnit = if (isKey) {
                                    prependCodecConfigIfMissing(bytes, codecConfigBytes)
                                } else {
                                    bytes
                                }
                                val tsUs = if (info.presentationTimeUs > 0L) {
                                    info.presentationTimeUs
                                } else {
                                    System.nanoTime() / 1000L
                                }
                                onAccessUnit(accessUnit, tsUs, isKey, isHevcActive)
                            }
                        }
                    } finally {
                        runCatching { encoder.releaseOutputBuffer(outIdx, false) }
                    }
                }
            }
        }
    }

    private fun prependCodecConfigIfMissing(frame: ByteArray, config: ByteArray?): ByteArray {
        if (config == null || config.isEmpty()) return frame
        if (frame.size >= config.size) {
            var matches = true
            for (i in config.indices) {
                if (frame[i] != config[i]) {
                    matches = false
                    break
                }
            }
            if (matches) return frame
        }
        val combined = ByteArray(config.size + frame.size)
        System.arraycopy(config, 0, combined, 0, config.size)
        System.arraycopy(frame, 0, combined, config.size, frame.size)
        return combined
    }

    private fun stopLocked() {
        running = false
        currentConfig = null

        val session = captureSession
        captureSession = null
        captureBuilder = null
        runCatching { session?.stopRepeating() }
        runCatching { session?.close() }

        val device = cameraDevice
        cameraDevice = null
        runCatching { device?.close() }

        val enc = codec
        codec = null
        runCatching { enc?.signalEndOfInputStream() }

        val encThread = encoderThread
        encoderThread = null
        if (encThread != null && encThread !== Thread.currentThread()) {
            runCatching { encThread.join(500L) }
        }

        runCatching { enc?.stop() }
        runCatching { enc?.release() }

        val surface = inputSurface
        inputSurface = null
        runCatching { surface?.release() }

        val camThread = cameraThread
        cameraThread = null
        cameraHandler = null
        runCatching {
            camThread?.quitSafely()
            if (camThread != null && camThread !== Thread.currentThread()) {
                camThread.join(500L)
            }
        }

        codecConfigBytes = null
    }

    private fun selectCameraId(lens: CameraLens): String? {
        return try {
            val ids = cameraManager.cameraIdList
            if (ids.isEmpty()) return null

            val wantedFacing = if (lens == CameraLens.FRONT) {
                CameraCharacteristics.LENS_FACING_FRONT
            } else {
                CameraCharacteristics.LENS_FACING_BACK
            }

            data class Candidate(val id: String, val minFocal: Float, val activeWidth: Int)

            val candidates = ids.mapNotNull { id ->
                val chars = cameraManager.getCameraCharacteristics(id)
                val facing = chars.get(CameraCharacteristics.LENS_FACING)
                if (facing != wantedFacing) return@mapNotNull null
                val focalLengths = chars.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)
                val minFocal = focalLengths?.minOrNull() ?: Float.MAX_VALUE
                val rect: Rect? = chars.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE)
                Candidate(id, minFocal, rect?.width() ?: 0)
            }

            if (candidates.isEmpty()) return ids.first()

            when (lens) {
                CameraLens.FRONT -> candidates.first().id
                CameraLens.BACK_ULTRAWIDE -> candidates.minByOrNull { it.minFocal }?.id
                CameraLens.BACK_MAIN -> {
                    // Prefer the primary back camera (typically ID "0"), else standard focal length.
                    candidates.firstOrNull { it.id == "0" }?.id
                        ?: candidates.sortedByDescending { it.minFocal }.firstOrNull()?.id
                }
            }
        } catch (e: Exception) {
            Log.e(TAG, "selectCameraId failed", e)
            null
        }
    }

    private fun selectVideoSize(chars: CameraCharacteristics, targetW: Int, targetH: Int): Size {
        val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
            ?: return Size(targetW, targetH)
        val sizes = map.getOutputSizes(MediaCodec::class.java) ?: return Size(targetW, targetH)
        sizes.firstOrNull { it.width == targetW && it.height == targetH }?.let { return it }
        return sizes
            .filter { it.width <= targetW && it.height <= targetH }
            .minByOrNull { abs(it.width - targetW) + abs(it.height - targetH) }
            ?: sizes.firstOrNull()
            ?: Size(targetW, targetH)
    }

    private fun selectFpsRange(chars: CameraCharacteristics, targetFps: Int): Range<Int> {
        val ranges = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)
            ?: return Range(targetFps, targetFps)
        ranges.firstOrNull { it.lower == targetFps && it.upper == targetFps }?.let { return it }
        return ranges
            .filter { it.upper >= targetFps && it.lower <= targetFps }
            .minByOrNull { (it.upper - it.lower) }
            ?: ranges.maxByOrNull { it.upper }
            ?: Range(targetFps, targetFps)
    }

    companion object {
        private const val TAG = "LowLatencyCamera"
    }
}
