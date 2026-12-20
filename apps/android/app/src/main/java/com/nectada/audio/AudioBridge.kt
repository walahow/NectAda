package com.nectada.audio

import android.util.Log

/**
 * JNI bridge to the native Google Oboe C++ ultra-low-latency audio engine (`libnectada_audio.so`).
 */
object AudioBridge {
    private const val TAG = "AudioBridge"

    @Volatile
    private var libraryLoaded: Boolean = false

    init {
        try {
            System.loadLibrary("nectada_audio")
            libraryLoaded = true
        } catch (t: UnsatisfiedLinkError) {
            Log.e(TAG, "Failed to load libnectada_audio.so", t)
            libraryLoaded = false
        }
    }

    val isAvailable: Boolean
        get() = libraryLoaded

    fun startSpeaker(targetBufferMs: Float): Boolean {
        if (!libraryLoaded) return false
        return nativeStartSpeaker(targetBufferMs)
    }

    fun stopSpeaker() {
        if (!libraryLoaded) return
        nativeStopSpeaker()
    }

    fun pushSpeakerPcm(
        data: ByteArray,
        offset: Int,
        length: Int,
        is24Bit: Boolean,
        isStereo: Boolean
    ) {
        if (!libraryLoaded) return
        nativePushSpeakerPcm(data, offset, length, is24Bit, isStereo)
    }

    fun setSpeakerGain(gain: Float) {
        if (!libraryLoaded) return
        nativeSetSpeakerGain(gain)
    }

    fun setTargetBufferMs(targetMs: Float) {
        if (!libraryLoaded) return
        nativeSetTargetBufferMs(targetMs)
    }

    fun startMic(channels: Int = 1): Boolean {
        if (!libraryLoaded) return false
        return nativeStartMic(channels)
    }

    fun stopMic() {
        if (!libraryLoaded) return
        nativeStopMic()
    }

    fun readMicPcm(outBytes: ByteArray, framesRequested: Int): Int {
        if (!libraryLoaded) return 0
        return nativeReadMicPcm(outBytes, framesRequested)
    }

    fun waitAndReadMicPcm(
        outBytes: ByteArray,
        dstOffset: Int,
        maxFrames: Int,
        timeoutMs: Int
    ): Int {
        if (!libraryLoaded) return 0
        return nativeWaitAndReadMicPcm(outBytes, dstOffset, maxFrames, timeoutMs)
    }

    fun setMicGain(gain: Float) {
        if (!libraryLoaded) return
        nativeSetMicGain(gain)
    }

    val bufferFillMs: Float
        get() = if (libraryLoaded) nativeGetBufferFillMs() else 0f

    val underrunCount: Long
        get() = if (libraryLoaded) nativeGetUnderrunCount() else 0L

    val overrunCount: Long
        get() = if (libraryLoaded) nativeGetOverrunCount() else 0L

    val nativeSampleRate: Int
        get() = if (libraryLoaded) nativeGetNativeSampleRate() else 48_000

    val nativeBurstFrames: Int
        get() = if (libraryLoaded) nativeGetNativeBurstFrames() else 192

    val micChannels: Int
        get() = if (libraryLoaded) nativeGetMicChannels() else 1

    val speakerModeLabel: String
        get() {
            if (!libraryLoaded) return "NATIVE N/A"
            val api = when (nativeGetSpeakerApi()) {
                1 -> "AAUDIO"
                2 -> "OPENSL"
                else -> "IDLE"
            }
            if (api == "IDLE") return "AAUDIO STANDBY"
            val mode = when (nativeGetSpeakerSharingMode()) {
                1 -> "EXCL"
                2 -> "SHARED"
                else -> "OFF"
            }
            return "$api · $mode"
        }

    fun resetStats() {
        if (!libraryLoaded) return
        nativeResetStats()
    }

    private external fun nativeStartSpeaker(targetBufferMs: Float): Boolean
    private external fun nativeStopSpeaker()
    private external fun nativePushSpeakerPcm(
        data: ByteArray,
        offset: Int,
        length: Int,
        is24Bit: Boolean,
        isStereo: Boolean
    )

    private external fun nativeSetSpeakerGain(gain: Float)
    private external fun nativeSetTargetBufferMs(targetMs: Float)
    private external fun nativeStartMic(channels: Int): Boolean
    private external fun nativeStopMic()
    private external fun nativeReadMicPcm(outBytes: ByteArray, framesRequested: Int): Int
    private external fun nativeWaitAndReadMicPcm(
        outBytes: ByteArray,
        dstOffset: Int,
        maxFrames: Int,
        timeoutMs: Int
    ): Int
    private external fun nativeSetMicGain(gain: Float)
    private external fun nativeGetBufferFillMs(): Float
    private external fun nativeGetUnderrunCount(): Long
    private external fun nativeGetOverrunCount(): Long
    private external fun nativeGetNativeSampleRate(): Int
    private external fun nativeGetNativeBurstFrames(): Int
    private external fun nativeGetSpeakerSharingMode(): Int
    private external fun nativeGetSpeakerApi(): Int
    private external fun nativeGetMicChannels(): Int
    private external fun nativeResetStats()
}
