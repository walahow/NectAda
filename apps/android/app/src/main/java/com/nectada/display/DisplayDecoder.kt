package com.nectada.display

import android.media.MediaCodec
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Process
import android.util.Log
import android.view.Surface
import com.nectada.net.VideoCodec

/**
 * Zero-copy asynchronous hardware [MediaCodec] video decoder outputting directly to a [Surface].
 *
 * - Runs [MediaCodec.Callback] on a dedicated display-priority [HandlerThread].
 * - Configures low-latency realtime decode (`KEY_LOW_LATENCY=1` on API 30+, `KEY_PRIORITY=0`,
 *   `KEY_OPERATING_RATE=Short.MAX_VALUE`).
 * - Gates decode on the first keyframe after configure/attach so there is zero green/corrupt flash.
 * - Uses a pre-allocated 2-slot reusable frame ring that drops the oldest pending non-keyframe
 *   P-frame while preserving keyframes so glass-to-glass latency stays pinned at < 1 frame.
 */
class DisplayDecoder(
    private val onRequestKeyframe: () -> Unit,
    private val onError: (String) -> Unit
) {
    private class FrameSlot(
        var data: ByteArray = ByteArray(INITIAL_SLOT_BYTES),
        var length: Int = 0,
        var timestampUs: Long = 0L,
        var isKeyframe: Boolean = false
    )

    // Serializes lifecycle transitions (attach/detach/configure/stop/release).
    // NEVER acquired inside MediaCodec.Callback or submitAccessUnit, preventing stop()/release() deadlocks.
    private val lifecycleLock = Any()

    // Protects lightweight shared decoder state & the 2-slot frame ring.
    // NEVER held while calling MediaCodec.stop() or MediaCodec.release().
    private val stateLock = Any()

    private var decodeThread: HandlerThread? = null
    private var decodeHandler: Handler? = null

    private var surface: Surface? = null
    private var hasConfig: Boolean = false
    private var configWidth: Int = 1920
    private var configHeight: Int = 1080
    private var configFps: Int = 60
    private var configCodec: VideoCodec = VideoCodec.H264

    @Volatile
    private var running: Boolean = false

    private var codec: MediaCodec? = null
    private var codecGeneration: Long = 0L
    private var waitingForKeyframe: Boolean = true
    private var drainScheduled: Boolean = false

    private val availableInputIndices = ArrayDeque<Int>(8)
    private val pendingFrames = ArrayDeque<FrameSlot>(RING_CAPACITY)
    private val freeSlots = ArrayDeque<FrameSlot>(RING_CAPACITY).apply {
        repeat(RING_CAPACITY) { addLast(FrameSlot()) }
    }

    fun attachSurface(surface: Surface) {
        var shouldRequestKeyframe = false
        synchronized(lifecycleLock) {
            if (!surface.isValid) {
                Log.w(TAG, "Ignoring invalid Surface in attachSurface()")
                return
            }
            val sameSurface = synchronized(stateLock) { this.surface === surface }
            if (sameSurface && running) {
                shouldRequestKeyframe = true
            } else {
                stopCodecInternal()
                synchronized(stateLock) {
                    this.surface = surface
                    waitingForKeyframe = true
                }
                if (hasConfig) {
                    startCodecInternal()
                }
                shouldRequestKeyframe = true
            }
        }
        if (shouldRequestKeyframe) {
            onRequestKeyframe()
        }
    }

    fun detachSurface() {
        synchronized(lifecycleLock) {
            synchronized(stateLock) {
                surface = null
            }
            stopCodecInternal()
        }
    }

    fun configure(width: Int, height: Int, fps: Int, codec: VideoCodec) {
        val safeWidth = width.coerceIn(320, 3840)
        val safeHeight = height.coerceIn(240, 2160)
        val safeFps = fps.coerceIn(15, 120)
        var shouldRequestKeyframe = false

        synchronized(lifecycleLock) {
            val unchanged = hasConfig &&
                configWidth == safeWidth &&
                configHeight == safeHeight &&
                configFps == safeFps &&
                configCodec == codec

            if (unchanged && running) {
                return
            }

            hasConfig = true
            configWidth = safeWidth
            configHeight = safeHeight
            configFps = safeFps
            configCodec = codec

            stopCodecInternal()
            val activeSurface = synchronized(stateLock) { surface }
            if (activeSurface != null && activeSurface.isValid) {
                startCodecInternal()
            }
            shouldRequestKeyframe = true
        }

        if (shouldRequestKeyframe) {
            onRequestKeyframe()
        }
    }

    fun submitAccessUnit(
        annexB: ByteArray,
        length: Int,
        timestampUs: Long,
        isKeyframe: Boolean,
        isHevc: Boolean
    ) {
        if (length <= 0 || length > annexB.size) return

        var handlerToPost: Handler? = null
        var genToPost = 0L

        synchronized(stateLock) {
            if (!running || codec == null) return

            val expectedHevc = (configCodec == VideoCodec.HEVC)
            if (isHevc != expectedHevc) {
                return
            }

            if (waitingForKeyframe) {
                if (!isKeyframe) return
                waitingForKeyframe = false
            }

            val slot = acquireSlotLocked(incomingIsKeyframe = isKeyframe) ?: return
            if (slot.data.size < length) {
                slot.data = ByteArray(maxOf(length, slot.data.size * 2))
            }
            System.arraycopy(annexB, 0, slot.data, 0, length)
            slot.length = length
            slot.timestampUs = timestampUs
            slot.isKeyframe = isKeyframe
            pendingFrames.addLast(slot)

            if (availableInputIndices.isNotEmpty() && !drainScheduled) {
                drainScheduled = true
                handlerToPost = decodeHandler
                genToPost = codecGeneration
            }
        }

        handlerToPost?.post { drainInputsOnCodecThread(genToPost) }
    }

    fun stop() {
        synchronized(lifecycleLock) {
            hasConfig = false
            stopCodecInternal()
        }
    }

    fun release() {
        synchronized(lifecycleLock) {
            hasConfig = false
            synchronized(stateLock) {
                surface = null
            }
            stopCodecInternal()
            val thread = synchronized(stateLock) {
                val t = decodeThread
                decodeThread = null
                decodeHandler = null
                t
            }
            if (thread != null) {
                runCatching { thread.quitSafely() }
                if (thread !== Thread.currentThread()) {
                    runCatching { thread.join(250L) }
                }
            }
        }
    }

    private fun ensureDecodeHandlerLocked(): Handler {
        val existing = synchronized(stateLock) { decodeHandler }
        if (existing != null && decodeThread?.isAlive == true) {
            return existing
        }
        val thread = HandlerThread("NectAdaDisplayDecode", Process.THREAD_PRIORITY_DISPLAY).apply {
            start()
        }
        val handler = Handler(thread.looper)
        synchronized(stateLock) {
            decodeThread = thread
            decodeHandler = handler
        }
        return handler
    }

    private fun startCodecInternal() {
        val activeSurface = synchronized(stateLock) { surface }
        if (activeSurface == null || !activeSurface.isValid) return
        val handler = ensureDecodeHandlerLocked()

        val width = configWidth
        val height = configHeight
        val fps = configFps
        val mime = configCodec.mimeType

        val attempts = booleanArrayOf(true, false)
        var lastError: Exception? = null

        for (withOperatingRate in attempts) {
            var mc: MediaCodec? = null
            try {
                mc = MediaCodec.createDecoderByType(mime)
                mc.setCallback(createCodecCallback(), handler)
                val format = MediaFormat.createVideoFormat(mime, width, height).apply {
                    setInteger(MediaFormat.KEY_FRAME_RATE, fps)
                    setInteger(MediaFormat.KEY_PRIORITY, 0)
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                        setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                    }
                    if (withOperatingRate) {
                        setInteger(MediaFormat.KEY_OPERATING_RATE, Short.MAX_VALUE.toInt())
                    }
                }
                mc.configure(format, activeSurface, null, 0)

                // Expose codec & running state BEFORE mc.start() so the very first async
                // onInputBufferAvailable callbacks are never dropped.
                synchronized(stateLock) {
                    clearQueuesLocked()
                    codec = mc
                    codecGeneration += 1L
                    waitingForKeyframe = true
                    drainScheduled = false
                    running = true
                }

                mc.start()
                Log.i(
                    TAG,
                    "Started async display decoder $mime ${width}x${height}@${fps} (operatingRateMax=$withOperatingRate)"
                )
                return
            } catch (e: Exception) {
                lastError = e
                Log.w(
                    TAG,
                    "Display decoder configure/start failed for $mime ${width}x${height}@$fps (operatingRateMax=$withOperatingRate)",
                    e
                )
                synchronized(stateLock) {
                    if (codec === mc) {
                        codec = null
                        running = false
                        codecGeneration += 1L
                        clearQueuesLocked()
                    }
                }
                runCatching { mc?.release() }
            }
        }

        val errMsg = "Failed to start $mime display decoder (${width}x${height}@$fps): ${lastError?.message ?: "unknown error"}"
        Log.e(TAG, errMsg, lastError)
        onError(errMsg)
    }

    private fun stopCodecInternal() {
        val oldCodec = synchronized(stateLock) {
            val prev = codec
            codec = null
            running = false
            codecGeneration += 1L
            waitingForKeyframe = true
            drainScheduled = false
            clearQueuesLocked()
            prev
        }
        if (oldCodec != null) {
            runCatching { oldCodec.stop() }
            runCatching { oldCodec.release() }
        }
    }

    private fun acquireSlotLocked(incomingIsKeyframe: Boolean): FrameSlot? {
        if (freeSlots.isNotEmpty()) {
            return freeSlots.removeFirst()
        }
        // Ring is full (decoder briefly behind): drop the oldest pending non-keyframe P-frame
        // while preserving keyframes so glass-to-glass latency stays pinned at < 1 frame.
        val evictIdx = pendingFrames.indexOfFirst { !it.isKeyframe }
        if (evictIdx >= 0) {
            return pendingFrames.removeAt(evictIdx)
        }
        // All pending slots currently hold keyframes:
        // only evict the oldest keyframe if the incoming frame is a newer keyframe.
        if (incomingIsKeyframe && pendingFrames.isNotEmpty()) {
            return pendingFrames.removeFirst()
        }
        return null
    }

    private fun clearQueuesLocked() {
        availableInputIndices.clear()
        while (pendingFrames.isNotEmpty()) {
            val slot = pendingFrames.removeFirst()
            slot.length = 0
            if (freeSlots.size < RING_CAPACITY) {
                freeSlots.addLast(slot)
            }
        }
    }

    private fun createCodecCallback(): MediaCodec.Callback = object : MediaCodec.Callback() {
        override fun onInputBufferAvailable(mc: MediaCodec, index: Int) {
            val gen = synchronized(stateLock) {
                if (!running || codec !== mc) return
                availableInputIndices.addLast(index)
                codecGeneration
            }
            drainInputsOnCodecThread(gen)
        }

        override fun onOutputBufferAvailable(
            mc: MediaCodec,
            index: Int,
            info: MediaCodec.BufferInfo
        ) {
            val active = synchronized(stateLock) { running && codec === mc }
            if (!active) {
                try {
                    mc.releaseOutputBuffer(index, false)
                } catch (_: IllegalStateException) {
                }
                return
            }
            try {
                // Immediate zero-copy presentation on the attached Surface.
                mc.releaseOutputBuffer(index, true)
            } catch (e: IllegalStateException) {
                Log.d(TAG, "Display output buffer release ignored on teardown/switch: ${e.message}")
            }
        }

        override fun onError(mc: MediaCodec, e: MediaCodec.CodecException) {
            val active = synchronized(stateLock) { running && codec === mc }
            if (!active) return
            Log.e(
                TAG,
                "Display MediaCodec error (recoverable=${e.isRecoverable}, transient=${e.isTransient})",
                e
            )
            onError("Display decoder error: ${e.diagnosticInfo}")
        }

        override fun onOutputFormatChanged(mc: MediaCodec, format: MediaFormat) {
            Log.i(TAG, "Display decoder output format: $format")
        }
    }

    private fun drainInputsOnCodecThread(expectedGen: Long) {
        while (true) {
            var activeCodec: MediaCodec? = null
            var inputIdx = -1
            var frame: FrameSlot? = null

            synchronized(stateLock) {
                drainScheduled = false
                if (!running || codecGeneration != expectedGen || codec == null) return
                if (availableInputIndices.isEmpty() || pendingFrames.isEmpty()) return
                activeCodec = codec
                inputIdx = availableInputIndices.removeFirst()
                frame = pendingFrames.removeFirst()
            }

            val mc = activeCodec ?: return
            val slot = frame ?: return
            var requestKeyframeAfter = false
            var errorMsg: String? = null
            var continueLoop = true

            try {
                val inputBuf = mc.getInputBuffer(inputIdx)
                if (inputBuf != null) {
                    inputBuf.clear()
                    if (slot.length <= inputBuf.remaining()) {
                        inputBuf.put(slot.data, 0, slot.length)
                        val flags = if (slot.isKeyframe) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0
                        val ptsUs = if (slot.timestampUs > 0L) {
                            slot.timestampUs
                        } else {
                            System.nanoTime() / 1000L
                        }
                        mc.queueInputBuffer(inputIdx, 0, slot.length, ptsUs, flags)
                    } else {
                        Log.w(
                            TAG,
                            "Display AU (${slot.length} B) exceeds input buffer (${inputBuf.remaining()} B); requesting keyframe"
                        )
                        synchronized(stateLock) {
                            if (running && codecGeneration == expectedGen) {
                                availableInputIndices.addFirst(inputIdx)
                                waitingForKeyframe = true
                            }
                        }
                        requestKeyframeAfter = true
                        continueLoop = false
                    }
                }
            } catch (e: IllegalStateException) {
                if (running) {
                    Log.d(TAG, "Display queueInputBuffer skipped during teardown/switch: ${e.message}")
                }
                continueLoop = false
            } catch (e: MediaCodec.CodecException) {
                Log.e(TAG, "Display MediaCodec queueInputBuffer error", e)
                errorMsg = "Display decoder input error: ${e.diagnosticInfo}"
                continueLoop = false
            } finally {
                synchronized(stateLock) {
                    slot.length = 0
                    if (freeSlots.size + pendingFrames.size < RING_CAPACITY) {
                        freeSlots.addLast(slot)
                    }
                }
            }

            if (requestKeyframeAfter) {
                onRequestKeyframe()
            }
            if (errorMsg != null) {
                onError(errorMsg)
            }
            if (!continueLoop) return
        }
    }

    companion object {
        private const val TAG = "DisplayDecoder"
        private const val RING_CAPACITY = 2
        private const val INITIAL_SLOT_BYTES = 128 * 1024
    }
}
