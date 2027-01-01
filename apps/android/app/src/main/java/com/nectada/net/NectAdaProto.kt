package com.nectada.net

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.EOFException
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

/**
 * Exact Kotlin mirror of `crates/nectada-proto/src/lib.rs` (Protocol v1).
 * All multi-byte binary fields are little-endian.
 */
object NectAdaProto {
    const val CONTROL_PORT: Int = 49200
    const val MEDIA_SPEAKER_PORT: Int = 49201
    const val MEDIA_UPSTREAM_PORT: Int = 49202
    const val MEDIA_VIDEO_USB_PORT: Int = 49203

    /** Android NsdManager expects the service type without trailing `.local.`. */
    const val MDNS_SERVICE_TYPE: String = "_nectada._tcp."

    const val PROTOCOL_VERSION: Int = 2
    const val MAGIC_0: Byte = 'N'.code.toByte()
    const val MAGIC_1: Byte = 'A'.code.toByte()
    const val MEDIA_HEADER_LEN: Int = 16
    const val VIDEO_FRAG_HEADER_LEN: Int = 4

    const val AUDIO_SAMPLE_RATE: Int = 48_000
    const val AUDIO_FRAME_SAMPLES: Int = 192
    const val MAX_UDP_VIDEO_PAYLOAD: Int = 1350

    /**
     * Over USB TCP the framing prefix is an unsigned 16-bit LE length (max 65535 B).
     * Frames <= 65000 B travel in a single VideoFragHeader (0/1); larger IDR frames split cleanly.
     */
    const val MAX_TCP_SINGLE_VIDEO_PAYLOAD: Int = 65_000
    const val MAX_TCP_SPLIT_VIDEO_PAYLOAD: Int = 32_768
    const val MAX_USB_VIDEO_FRAME_BYTES: Int = 2 * 1024 * 1024
    const val MAX_CONTROL_FRAME_BYTES: Int = 1_048_576
    const val MAX_CUSTOM_DOCK_MACROS: Int = 8
    const val HID_PACKET_LEN: Int = 8
    const val MAX_INPUT_TEXT_CHARS: Int = 256
    const val DSCP_EF_TOS: Int = 0xB8
    const val DSCP_AF41_TOS: Int = 0x88

    object Flags {
        const val END_OR_KEYFRAME: Int = 1 shl 0
        const val PCM_24BIT: Int = 1 shl 1
        const val VIDEO_HEVC: Int = 1 shl 2
        const val STEREO: Int = 1 shl 3
    }

    enum class StreamId(val value: Int) {
        SPEAKER_PCM(1),
        MIC_PCM(2),
        VIDEO_CHUNK(3),
        PING(4),
        PONG(5),
        HID_INPUT(6),
        DISPLAY_VIDEO(7);

        companion object {
            fun fromByte(b: Byte): StreamId? = when (b.toInt() and 0xFF) {
                1 -> SPEAKER_PCM
                2 -> MIC_PCM
                3 -> VIDEO_CHUNK
                4 -> PING
                5 -> PONG
                6 -> HID_INPUT
                7 -> DISPLAY_VIDEO
                else -> null
            }
        }
    }

    data class MediaHeader(
        val streamId: StreamId,
        val flags: Int,
        val seq: Long,
        val timestampUs: Long
    ) {
        fun encodeInto(dst: ByteArray, offset: Int = 0) {
            require(dst.size - offset >= MEDIA_HEADER_LEN) {
                "buffer too small for MediaHeader"
            }
            dst[offset] = MAGIC_0
            dst[offset + 1] = MAGIC_1
            dst[offset + 2] = streamId.value.toByte()
            dst[offset + 3] = (flags and 0xFF).toByte()
            putU32Le(dst, offset + 4, seq)
            putU64Le(dst, offset + 8, timestampUs)
        }

        fun toBytes(): ByteArray {
            val buf = ByteArray(MEDIA_HEADER_LEN)
            encodeInto(buf, 0)
            return buf
        }

        companion object {
            fun decode(src: ByteArray, offset: Int = 0, length: Int = src.size - offset): MediaHeader? {
                if (length < MEDIA_HEADER_LEN || offset < 0 || offset + MEDIA_HEADER_LEN > src.size) {
                    return null
                }
                if (src[offset] != MAGIC_0 || src[offset + 1] != MAGIC_1) {
                    return null
                }
                val streamId = StreamId.fromByte(src[offset + 2]) ?: return null
                val flags = src[offset + 3].toInt() and 0xFF
                val seq = getU32Le(src, offset + 4)
                val timestampUs = getU64Le(src, offset + 8)
                return MediaHeader(streamId, flags, seq, timestampUs)
            }
        }
    }

    data class VideoFragHeader(
        val frameId: Int,
        val fragIdx: Int,
        val fragCount: Int
    ) {
        fun encodeInto(dst: ByteArray, offset: Int = 0) {
            require(dst.size - offset >= VIDEO_FRAG_HEADER_LEN) {
                "buffer too small for VideoFragHeader"
            }
            putU16Le(dst, offset, frameId and 0xFFFF)
            dst[offset + 2] = (fragIdx and 0xFF).toByte()
            dst[offset + 3] = (fragCount and 0xFF).toByte()
        }

        fun toBytes(): ByteArray {
            val buf = ByteArray(VIDEO_FRAG_HEADER_LEN)
            encodeInto(buf, 0)
            return buf
        }

        companion object {
            fun decode(src: ByteArray, offset: Int = 0, length: Int = src.size - offset): VideoFragHeader? {
                if (length < VIDEO_FRAG_HEADER_LEN || offset < 0 || offset + VIDEO_FRAG_HEADER_LEN > src.size) {
                    return null
                }
                val frameId = getU16Le(src, offset)
                val fragIdx = src[offset + 2].toInt() and 0xFF
                val fragCount = src[offset + 3].toInt() and 0xFF
                if (fragCount == 0 || fragIdx >= fragCount) {
                    return null
                }
                return VideoFragHeader(frameId, fragIdx, fragCount)
            }
        }
    }

    class SeqCounter(initial: Long = 0L) {
        private var current: Long = initial and 0xFFFF_FFFFL
        fun next(): Long {
            val v = current
            current = (current + 1L) and 0xFFFF_FFFFL
            return v
        }
    }

    /**
     * Fragments an Annex-B video access unit into wire packets (`MediaHeader + VideoFragHeader + payload`).
     * Returns empty list if the frame would exceed the 255-fragment protocol limit.
     */
    fun fragmentVideoFrame(
        frameId: Int,
        seqCounter: SeqCounter,
        timestampUs: Long,
        isKeyframe: Boolean,
        isHevc: Boolean,
        annexB: ByteArray,
        maxChunk: Int
    ): List<ByteArray> {
        if (annexB.isEmpty()) return emptyList()
        val chunkSize = maxChunk.coerceAtLeast(128)
        val totalChunks = ((annexB.size + chunkSize - 1) / chunkSize).coerceAtLeast(1)
        if (totalChunks > 255) {
            return emptyList()
        }

        var headerFlags = 0
        if (isKeyframe) headerFlags = headerFlags or Flags.END_OR_KEYFRAME
        if (isHevc) headerFlags = headerFlags or Flags.VIDEO_HEVC

        val out = ArrayList<ByteArray>(totalChunks)
        for (idx in 0 until totalChunks) {
            val start = idx * chunkSize
            val end = minOf(start + chunkSize, annexB.size)
            val sliceLen = end - start
            val pkt = ByteArray(MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN + sliceLen)

            MediaHeader(
                streamId = StreamId.VIDEO_CHUNK,
                flags = headerFlags,
                seq = seqCounter.next(),
                timestampUs = timestampUs
            ).encodeInto(pkt, 0)

            VideoFragHeader(
                frameId = frameId and 0xFFFF,
                fragIdx = idx,
                fragCount = totalChunks
            ).encodeInto(pkt, MEDIA_HEADER_LEN)

            System.arraycopy(annexB, start, pkt, MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN, sliceLen)
            out.add(pkt)
        }
        return out
    }

    /**
     * Zero-allocation streaming video fragmenter: builds each `[16B MediaHeader][4B VideoFragHeader][slice]`
     * directly inside [scratchBuf] and invokes [onFragment] with `(scratchBuf, totalLen)`.
     * Returns the number of fragments emitted, or `0` if empty or exceeding the 255-fragment limit.
     */
    inline fun forEachVideoFragment(
        frameId: Int,
        seqCounter: SeqCounter,
        timestampUs: Long,
        isKeyframe: Boolean,
        isHevc: Boolean,
        annexB: ByteArray,
        annexBLen: Int,
        maxChunk: Int,
        scratchBuf: ByteArray,
        onFragment: (ByteArray, Int) -> Unit
    ): Int {
        if (annexBLen <= 0 || annexBLen > annexB.size) return 0
        val chunkSize = maxChunk.coerceAtLeast(128)
        val totalChunks = ((annexBLen + chunkSize - 1) / chunkSize).coerceAtLeast(1)
        if (totalChunks > 255) {
            return 0
        }

        val maxPktLen = MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN + minOf(chunkSize, annexBLen)
        require(scratchBuf.size >= maxPktLen) {
            "scratchBuf too small: need $maxPktLen, got ${scratchBuf.size}"
        }

        var headerFlags = 0
        if (isKeyframe) headerFlags = headerFlags or Flags.END_OR_KEYFRAME
        if (isHevc) headerFlags = headerFlags or Flags.VIDEO_HEVC

        val fid = frameId and 0xFFFF
        scratchBuf[0] = MAGIC_0
        scratchBuf[1] = MAGIC_1
        scratchBuf[2] = StreamId.VIDEO_CHUNK.value.toByte()
        scratchBuf[3] = (headerFlags and 0xFF).toByte()
        putU64Le(scratchBuf, 8, timestampUs)
        putU16Le(scratchBuf, MEDIA_HEADER_LEN, fid)
        scratchBuf[MEDIA_HEADER_LEN + 3] = (totalChunks and 0xFF).toByte()

        for (idx in 0 until totalChunks) {
            val start = idx * chunkSize
            val end = minOf(start + chunkSize, annexBLen)
            val sliceLen = end - start

            putU32Le(scratchBuf, 4, seqCounter.next())
            scratchBuf[MEDIA_HEADER_LEN + 2] = (idx and 0xFF).toByte()
            System.arraycopy(annexB, start, scratchBuf, MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN, sliceLen)

            onFragment(scratchBuf, MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN + sliceLen)
        }
        return totalChunks
    }

    val controlJson: Json = Json {
        classDiscriminator = "type"
        encodeDefaults = true
        ignoreUnknownKeys = true
    }

    fun encodeControlFrame(msg: ControlMessage): ByteArray {
        val payload = controlJson.encodeToString(ControlMessage.serializer(), msg)
            .encodeToByteArray()
        val out = ByteArray(4 + payload.size)
        putU32Le(out, 0, payload.size.toLong())
        System.arraycopy(payload, 0, out, 4, payload.size)
        return out
    }

    fun decodeControlPayload(utf8Bytes: ByteArray): ControlMessage {
        return controlJson.decodeFromString(
            ControlMessage.serializer(),
            utf8Bytes.decodeToString()
        )
    }

    @Throws(IOException::class)
    fun writeControlFrame(out: OutputStream, msg: ControlMessage) {
        val frame = encodeControlFrame(msg)
        out.write(frame)
        out.flush()
    }

    @Throws(IOException::class)
    fun readControlFrame(input: InputStream): ControlMessage? {
        val lenBuf = ByteArray(4)
        if (!readFullyOrEof(input, lenBuf, 0, 4)) return null
        val len = getU32Le(lenBuf, 0)
        if (len <= 0L || len > MAX_CONTROL_FRAME_BYTES) {
            throw IOException("Invalid control frame length: $len")
        }
        val body = ByteArray(len.toInt())
        if (!readFullyOrEof(input, body, 0, body.size)) {
            throw EOFException("Truncated control frame body")
        }
        return decodeControlPayload(body)
    }

    @Throws(IOException::class)
    fun writeEncryptedControlFrame(
        out: OutputStream,
        cipher: NectAdaCrypto.ControlCipher,
        msg: ControlMessage
    ) {
        val plaintext = controlJson.encodeToString(ControlMessage.serializer(), msg)
            .encodeToByteArray()
        val ct = cipher.encrypt(plaintext)
        val frame = ByteArray(4 + ct.size)
        putU32Le(frame, 0, ct.size.toLong())
        System.arraycopy(ct, 0, frame, 4, ct.size)
        out.write(frame)
        out.flush()
    }

    @Throws(IOException::class)
    fun readEncryptedControlFrame(
        input: InputStream,
        cipher: NectAdaCrypto.ControlCipher
    ): ControlMessage? {
        val lenBuf = ByteArray(4)
        if (!readFullyOrEof(input, lenBuf, 0, 4)) return null
        val len = getU32Le(lenBuf, 0)
        if (len < NectAdaCrypto.GCM_TAG_LEN.toLong() || len > (MAX_CONTROL_FRAME_BYTES + NectAdaCrypto.GCM_TAG_LEN).toLong()) {
            throw IOException("Invalid encrypted control frame length: $len")
        }
        val ct = ByteArray(len.toInt())
        if (!readFullyOrEof(input, ct, 0, ct.size)) {
            throw EOFException("Truncated encrypted control frame body")
        }
        val pt = try {
            cipher.decrypt(ct)
        } catch (e: Exception) {
            throw IOException("Control frame AES-256-GCM authentication failed", e)
        }
        return decodeControlPayload(pt)
    }

    @Throws(IOException::class)
    fun writeTcpMediaPacket(out: OutputStream, packet: ByteArray) {
        require(packet.size in 1..65_535) {
            "TCP media packet size out of u16 bounds: ${packet.size}"
        }
        val prefix = ByteArray(2)
        putU16Le(prefix, 0, packet.size)
        out.write(prefix)
        out.write(packet)
        out.flush()
    }

    @Throws(IOException::class)
    fun readTcpMediaPacket(
        input: InputStream,
        scratch: ByteArray,
        lenBuf: ByteArray = ByteArray(2)
    ): Int {
        if (!readFullyOrEof(input, lenBuf, 0, 2)) return -1
        val len = getU16Le(lenBuf, 0)
        if (len <= 0) return 0
        if (len > scratch.size) {
            // Drain oversized packet cleanly rather than stalling stream framing.
            var remaining = len
            while (remaining > 0) {
                val n = input.read(scratch, 0, minOf(remaining, scratch.size))
                if (n < 0) return -1
                remaining -= n
            }
            return 0
        }
        if (!readFullyOrEof(input, scratch, 0, len)) return -1
        return len
    }

    @Throws(IOException::class)
    fun writeTcpVideoPacket(
        out: OutputStream,
        packet: ByteArray,
        length: Int = packet.size,
        lenBuf: ByteArray = ByteArray(4)
    ) {
        require(length in 1..MAX_USB_VIDEO_FRAME_BYTES && length <= packet.size) {
            "TCP video packet size out of bounds: $length"
        }
        require(lenBuf.size >= 4) { "lenBuf must be at least 4 bytes" }
        putU32Le(lenBuf, 0, length.toLong())
        out.write(lenBuf, 0, 4)
        out.write(packet, 0, length)
        out.flush()
    }

    @Throws(IOException::class)
    fun readTcpVideoPacket(
        input: InputStream,
        dst: ByteArray,
        lenBuf: ByteArray = ByteArray(4)
    ): Int {
        require(lenBuf.size >= 4) { "lenBuf must be at least 4 bytes" }
        if (!readFullyOrEof(input, lenBuf, 0, 4)) return -1
        val lenLong = getU32Le(lenBuf, 0)
        if (lenLong <= 0L) return 0
        if (lenLong > MAX_USB_VIDEO_FRAME_BYTES.toLong()) {
            throw IOException("Oversized USB video packet: $lenLong B")
        }
        val len = lenLong.toInt()
        if (len > dst.size) {
            // Drain oversized packet cleanly rather than stalling stream framing.
            var remaining = len
            while (remaining > 0) {
                val n = input.read(dst, 0, minOf(remaining, dst.size))
                if (n < 0) return -1
                remaining -= n
            }
            return 0
        }
        if (!readFullyOrEof(input, dst, 0, len)) return -1
        return len
    }

    @Throws(IOException::class)
    fun readFullyOrEof(input: InputStream, dst: ByteArray, offset: Int, length: Int): Boolean {
        var readTotal = 0
        while (readTotal < length) {
            val n = input.read(dst, offset + readTotal, length - readTotal)
            if (n < 0) {
                if (readTotal == 0) return false
                throw EOFException("Unexpected EOF after $readTotal / $length bytes")
            }
            readTotal += n
        }
        return true
    }

    fun putU16Le(dst: ByteArray, offset: Int, value: Int) {
        dst[offset] = (value and 0xFF).toByte()
        dst[offset + 1] = ((value ushr 8) and 0xFF).toByte()
    }

    fun getU16Le(src: ByteArray, offset: Int): Int {
        return (src[offset].toInt() and 0xFF) or
            ((src[offset + 1].toInt() and 0xFF) shl 8)
    }

    fun putU32Le(dst: ByteArray, offset: Int, value: Long) {
        dst[offset] = (value and 0xFFL).toByte()
        dst[offset + 1] = ((value ushr 8) and 0xFFL).toByte()
        dst[offset + 2] = ((value ushr 16) and 0xFFL).toByte()
        dst[offset + 3] = ((value ushr 24) and 0xFFL).toByte()
    }

    fun getU32Le(src: ByteArray, offset: Int): Long {
        return (src[offset].toLong() and 0xFFL) or
            ((src[offset + 1].toLong() and 0xFFL) shl 8) or
            ((src[offset + 2].toLong() and 0xFFL) shl 16) or
            ((src[offset + 3].toLong() and 0xFFL) shl 24)
    }

    fun putU64Le(dst: ByteArray, offset: Int, value: Long) {
        dst[offset] = (value and 0xFFL).toByte()
        dst[offset + 1] = ((value ushr 8) and 0xFFL).toByte()
        dst[offset + 2] = ((value ushr 16) and 0xFFL).toByte()
        dst[offset + 3] = ((value ushr 24) and 0xFFL).toByte()
        dst[offset + 4] = ((value ushr 32) and 0xFFL).toByte()
        dst[offset + 5] = ((value ushr 40) and 0xFFL).toByte()
        dst[offset + 6] = ((value ushr 48) and 0xFFL).toByte()
        dst[offset + 7] = ((value ushr 56) and 0xFFL).toByte()
    }

    fun getU64Le(src: ByteArray, offset: Int): Long {
        return (src[offset].toLong() and 0xFFL) or
            ((src[offset + 1].toLong() and 0xFFL) shl 8) or
            ((src[offset + 2].toLong() and 0xFFL) shl 16) or
            ((src[offset + 3].toLong() and 0xFFL) shl 24) or
            ((src[offset + 4].toLong() and 0xFFL) shl 32) or
            ((src[offset + 5].toLong() and 0xFFL) shl 40) or
            ((src[offset + 6].toLong() and 0xFFL) shl 48) or
            ((src[offset + 7].toLong() and 0xFFL) shl 56)
    }
}

@Serializable
enum class LatencyMode {
    @SerialName("ultra_game")
    ULTRA_GAME,

    @SerialName("balanced")
    BALANCED,

    @SerialName("stable")
    STABLE;

    fun targetBufferMs(isUsb: Boolean): Float = when (this) {
        ULTRA_GAME -> if (isUsb) 12.0f else 18.0f
        BALANCED -> if (isUsb) 18.0f else 26.0f
        STABLE -> if (isUsb) 28.0f else 40.0f
    }
}

@Serializable
enum class VideoPreset {
    @SerialName("high")
    HIGH,

    @SerialName("balanced")
    BALANCED,

    @SerialName("lite")
    LITE;

    val bitrateBps: Int
        get() = when (this) {
            HIGH -> 22_000_000
            BALANCED -> 12_000_000
            LITE -> 6_000_000
        }

    val label: String
        get() = when (this) {
            HIGH -> "22M"
            BALANCED -> "12M"
            LITE -> "6M"
        }
}

@Serializable
enum class VideoCodec {
    @SerialName("h264")
    H264,

    @SerialName("hevc")
    HEVC;

    val mimeType: String
        get() = when (this) {
            H264 -> "video/avc"
            HEVC -> "video/hevc"
        }
}

@Serializable
enum class CameraLens {
    @SerialName("back_main")
    BACK_MAIN,

    @SerialName("back_ultrawide")
    BACK_ULTRAWIDE,

    @SerialName("front")
    FRONT
}

@Serializable
enum class AuthMode {
    @SerialName("pin")
    PIN,

    @SerialName("psk")
    PSK
}

@Serializable
enum class DockAction {
    @SerialName("toggle_mic")
    TOGGLE_MIC,

    @SerialName("toggle_speaker")
    TOGGLE_SPEAKER,

    @SerialName("toggle_camera")
    TOGGLE_CAMERA,

    @SerialName("toggle_torch")
    TOGGLE_TORCH,

    @SerialName("cycle_lens")
    CYCLE_LENS,

    @SerialName("media_prev")
    MEDIA_PREV,

    @SerialName("media_play_pause")
    MEDIA_PLAY_PAUSE,

    @SerialName("media_next")
    MEDIA_NEXT,

    @SerialName("key_escape")
    KEY_ESCAPE,

    @SerialName("screen_snip")
    SCREEN_SNIP,

    @SerialName("task_view")
    TASK_VIEW,

    @SerialName("emoji_picker")
    EMOJI_PICKER,

    @SerialName("clipboard_history")
    CLIPBOARD_HISTORY,

    @SerialName("show_desktop")
    SHOW_DESKTOP,

    @SerialName("lock_pc")
    LOCK_PC,

    @SerialName("hd2_reinforce_wasd")
    HD2_REINFORCE_WASD,

    @SerialName("hd2_reinforce_arrows")
    HD2_REINFORCE_ARROWS,

    @SerialName("hd2_hellbomb_wasd")
    HD2_HELLBOMB_WASD,

    @SerialName("hd2_hellbomb_arrows")
    HD2_HELLBOMB_ARROWS,

    @SerialName("hd2_buzzard_napalm_wasd")
    HD2_BUZZARD_NAPALM_WASD,

    @SerialName("hd2_buzzard_napalm_arrows")
    HD2_BUZZARD_NAPALM_ARROWS,

    @SerialName("hd2_buzzard_mini_nuke_wasd")
    HD2_BUZZARD_MINI_NUKE_WASD,

    @SerialName("hd2_buzzard_mini_nuke_arrows")
    HD2_BUZZARD_MINI_NUKE_ARROWS
}

@Serializable
enum class ClipboardKind {
    @SerialName("empty")
    EMPTY,

    @SerialName("text")
    TEXT,

    @SerialName("image")
    IMAGE,

    @SerialName("files")
    FILES,

    @SerialName("protected")
    PROTECTED
}

@Serializable
enum class StratagemDir {
    @SerialName("up")
    UP,

    @SerialName("down")
    DOWN,

    @SerialName("left")
    LEFT,

    @SerialName("right")
    RIGHT
}

@Serializable
enum class DockMacroAccent {
    @SerialName("neutral")
    NEUTRAL,

    @SerialName("live")
    LIVE,

    @SerialName("amber")
    AMBER,

    @SerialName("gold")
    GOLD
}

@Serializable
data class DockMacroButton(
    @SerialName("id") val id: String,
    @SerialName("label") val label: String,
    @SerialName("sublabel") val sublabel: String = "",
    @SerialName("accent") val accent: DockMacroAccent = DockMacroAccent.NEUTRAL
)

fun defaultDockMacroButtons(): List<DockMacroButton> = listOf(
    DockMacroButton(
        id = "preset-escape",
        label = "ESC",
        sublabel = "KEY",
        accent = DockMacroAccent.NEUTRAL
    ),
    DockMacroButton(
        id = "preset-snip",
        label = "SNIP",
        sublabel = "WIN+SHIFT+S",
        accent = DockMacroAccent.NEUTRAL
    ),
    DockMacroButton(
        id = "preset-task-view",
        label = "TASK VIEW",
        sublabel = "WIN+TAB",
        accent = DockMacroAccent.NEUTRAL
    ),
    DockMacroButton(
        id = "preset-emoji",
        label = "EMOJI",
        sublabel = "WIN+.",
        accent = DockMacroAccent.NEUTRAL
    ),
    DockMacroButton(
        id = "preset-desktop",
        label = "DESKTOP",
        sublabel = "WIN+D",
        accent = DockMacroAccent.NEUTRAL
    ),
    DockMacroButton(
        id = "preset-lock",
        label = "LOCK PC",
        sublabel = "WIN+L",
        accent = DockMacroAccent.AMBER
    )
)

@Serializable
sealed interface ControlMessage {
    @Serializable
    @SerialName("auth_init")
    data class AuthInit(
        @SerialName("protocol_version") val protocolVersion: Int,
        @SerialName("client_id") val clientId: String,
        @SerialName("host_name") val hostName: String,
        @SerialName("client_eph_pub") val clientEphPub: String,
        @SerialName("client_nonce") val clientNonce: String,
        @SerialName("has_psk") val hasPsk: Boolean,
        @SerialName("app_version") val appVersion: String? = null
    ) : ControlMessage

    @Serializable
    @SerialName("auth_challenge")
    data class AuthChallenge(
        @SerialName("protocol_version") val protocolVersion: Int,
        @SerialName("device_id") val deviceId: String,
        @SerialName("server_eph_pub") val serverEphPub: String,
        @SerialName("server_nonce") val serverNonce: String,
        @SerialName("auth_mode") val authMode: AuthMode
    ) : ControlMessage

    @Serializable
    @SerialName("auth_verify")
    data class AuthVerify(
        @SerialName("client_proof") val clientProof: String
    ) : ControlMessage

    @Serializable
    @SerialName("auth_ok")
    data class AuthOk(
        @SerialName("server_proof") val serverProof: String,
        @SerialName("device_name") val deviceName: String,
        @SerialName("android_api") val androidApi: Long,
        @SerialName("native_sample_rate") val nativeSampleRate: Long,
        @SerialName("native_burst_frames") val nativeBurstFrames: Long,
        @SerialName("speaker_udp_port") val speakerUdpPort: Int,
        @SerialName("upstream_udp_port") val upstreamUdpPort: Int,
        @SerialName("app_version") val appVersion: String? = null
    ) : ControlMessage

    @Serializable
    @SerialName("auth_error")
    data class AuthError(
        @SerialName("reason") val reason: String
    ) : ControlMessage

    @Serializable
    @SerialName("hello")
    data class Hello(
        @SerialName("protocol_version") val protocolVersion: Int,
        @SerialName("device_name") val deviceName: String,
        @SerialName("android_api") val androidApi: Long,
        @SerialName("native_sample_rate") val nativeSampleRate: Long,
        @SerialName("native_burst_frames") val nativeBurstFrames: Long
    ) : ControlMessage

    @Serializable
    @SerialName("welcome")
    data class Welcome(
        @SerialName("protocol_version") val protocolVersion: Int,
        @SerialName("host_name") val hostName: String,
        @SerialName("speaker_udp_port") val speakerUdpPort: Int,
        @SerialName("upstream_udp_port") val upstreamUdpPort: Int
    ) : ControlMessage

    @Serializable
    @SerialName("configure_audio")
    data class ConfigureAudio(
        @SerialName("speaker_enabled") val speakerEnabled: Boolean,
        @SerialName("mic_enabled") val micEnabled: Boolean,
        @SerialName("pcm_24bit") val pcm24Bit: Boolean,
        @SerialName("latency_mode") val latencyMode: LatencyMode,
        @SerialName("speaker_gain") val speakerGain: Float,
        @SerialName("mic_gain") val micGain: Float
    ) : ControlMessage

    @Serializable
    @SerialName("configure_camera")
    data class ConfigureCamera(
        @SerialName("enabled") val enabled: Boolean,
        @SerialName("width") val width: Long,
        @SerialName("height") val height: Long,
        @SerialName("fps") val fps: Long,
        @SerialName("preset") val preset: VideoPreset,
        @SerialName("codec") val codec: VideoCodec,
        @SerialName("lens") val lens: CameraLens,
        @SerialName("torch") val torch: Boolean,
        @SerialName("lock_ae_af") val lockAeAf: Boolean
    ) : ControlMessage

    @Serializable
    @SerialName("request_keyframe")
    data object RequestKeyframe : ControlMessage

    @Serializable
    @SerialName("set_oled_blackout")
    data class SetOledBlackout(
        @SerialName("enabled") val enabled: Boolean
    ) : ControlMessage

    @Serializable
    @SerialName("latency_impulse")
    data class LatencyImpulse(
        @SerialName("probe_id") val probeId: Long
    ) : ControlMessage

    @Serializable
    @SerialName("phone_telemetry")
    data class PhoneTelemetry(
        @SerialName("buffer_fill_ms") val bufferFillMs: Float,
        @SerialName("underruns") val underruns: Long,
        @SerialName("overruns") val overruns: Long,
        @SerialName("battery_pct") val batteryPct: Int,
        @SerialName("temp_c") val tempC: Float,
        @SerialName("oled_blackout") val oledBlackout: Boolean
    ) : ControlMessage

    @Serializable
    @SerialName("heartbeat")
    data class Heartbeat(
        @SerialName("timestamp_us") val timestampUs: Long
    ) : ControlMessage

    @Serializable
    @SerialName("dock_action")
    data class DockActionMessage(
        @SerialName("action") val action: DockAction
    ) : ControlMessage

    @Serializable
    @SerialName("run_stratagem")
    data class RunStratagem(
        @SerialName("sequence") val sequence: List<StratagemDir>,
        @SerialName("use_arrows") val useArrows: Boolean
    ) : ControlMessage

    @Serializable
    @SerialName("dock_state")
    data class DockState(
        @SerialName("speaker_enabled") val speakerEnabled: Boolean = false,
        @SerialName("mic_enabled") val micEnabled: Boolean = false,
        @SerialName("camera_enabled") val cameraEnabled: Boolean = false,
        @SerialName("torch_enabled") val torchEnabled: Boolean = false,
        @SerialName("lens") val lens: CameraLens = CameraLens.FRONT,
        @SerialName("media_source") val mediaSource: String? = null,
        @SerialName("media_title") val mediaTitle: String? = null,
        @SerialName("media_artist") val mediaArtist: String? = null,
        @SerialName("media_playing") val mediaPlaying: Boolean = false,
        @SerialName("media_thumbnail_b64") val mediaThumbnailB64: String? = null,
        @SerialName("clipboard_kind") val clipboardKind: ClipboardKind = ClipboardKind.EMPTY,
        @SerialName("clipboard_preview") val clipboardPreview: String? = null,
        @SerialName("clipboard_image_b64") val clipboardImageB64: String? = null
    ) : ControlMessage

    @Serializable
    @SerialName("sync_dock_macros")
    data class SyncDockMacros(
        @SerialName("macros") val macros: List<DockMacroButton>
    ) : ControlMessage

    @Serializable
    @SerialName("run_custom_macro")
    data class RunCustomMacro(
        @SerialName("id") val id: String
    ) : ControlMessage

    @Serializable
    @SerialName("input_text")
    data class InputText(
        @SerialName("text") val text: String
    ) : ControlMessage

    @Serializable
    @SerialName("configure_display")
    data class ConfigureDisplay(
        @SerialName("enabled") val enabled: Boolean,
        @SerialName("width") val width: Int,
        @SerialName("height") val height: Int,
        @SerialName("fps") val fps: Int,
        @SerialName("codec") val codec: VideoCodec,
        @SerialName("bitrate_bps") val bitrateBps: Int
    ) : ControlMessage

    @Serializable
    @SerialName("request_display_keyframe")
    data object RequestDisplayKeyframe : ControlMessage

    @Serializable
    @SerialName("set_display_active")
    data class SetDisplayActive(
        @SerialName("enabled") val enabled: Boolean
    ) : ControlMessage
}

enum class HidButton(val value: Int) {
    LEFT(1),
    RIGHT(2),
    MIDDLE(3),
    X1(4),
    X2(5);

    companion object {
        fun fromByte(b: Byte): HidButton? = when (b.toInt() and 0xFF) {
            1 -> LEFT
            2 -> RIGHT
            3 -> MIDDLE
            4 -> X1
            5 -> X2
            else -> null
        }
    }
}

enum class TouchPhase(val value: Int) {
    DOWN(1),
    MOVE(2),
    UP(3),
    CANCEL(4);

    companion object {
        fun fromByte(b: Byte): TouchPhase? = when (b.toInt() and 0xFF) {
            1 -> DOWN
            2 -> MOVE
            3 -> UP
            4 -> CANCEL
            else -> null
        }
    }
}

sealed interface HidEvent {
    data class MouseMove(val dx: Int, val dy: Int) : HidEvent
    data class MouseButton(val button: HidButton, val pressed: Boolean) : HidEvent
    data class MouseWheel(val deltaX: Int, val deltaY: Int) : HidEvent
    data class KeyEvent(val scan: Int, val extended: Boolean, val pressed: Boolean) : HidEvent
    data object ReleaseAll : HidEvent
    data class MouseMoveAbs(val xNorm: Int, val yNorm: Int) : HidEvent
    data class TouchContact(
        val contactId: Int,
        val phase: TouchPhase,
        val xNorm: Int,
        val yNorm: Int
    ) : HidEvent

    fun encodeInto(dst: ByteArray, offset: Int = 0) {
        require(offset >= 0 && dst.size - offset >= NectAdaProto.HID_PACKET_LEN) {
            "buffer too small for HidEvent"
        }
        when (this) {
            is MouseMove -> {
                dst[offset] = 1
                dst[offset + 1] = 0
                NectAdaProto.putU16Le(dst, offset + 2, dx.coerceIn(-32768, 32767) and 0xFFFF)
                NectAdaProto.putU16Le(dst, offset + 4, dy.coerceIn(-32768, 32767) and 0xFFFF)
                dst[offset + 6] = 0
                dst[offset + 7] = 0
            }

            is MouseButton -> {
                dst[offset] = 2
                dst[offset + 1] = button.value.toByte()
                dst[offset + 2] = if (pressed) 1 else 0
                dst[offset + 3] = 0
                dst[offset + 4] = 0
                dst[offset + 5] = 0
                dst[offset + 6] = 0
                dst[offset + 7] = 0
            }

            is MouseWheel -> {
                dst[offset] = 3
                dst[offset + 1] = 0
                NectAdaProto.putU16Le(dst, offset + 2, deltaX.coerceIn(-32768, 32767) and 0xFFFF)
                NectAdaProto.putU16Le(dst, offset + 4, deltaY.coerceIn(-32768, 32767) and 0xFFFF)
                dst[offset + 6] = 0
                dst[offset + 7] = 0
            }

            is KeyEvent -> {
                dst[offset] = 4
                dst[offset + 1] = if (extended) 1 else 0
                dst[offset + 2] = if (pressed) 1 else 0
                dst[offset + 3] = 0
                NectAdaProto.putU16Le(dst, offset + 4, scan and 0xFFFF)
                dst[offset + 6] = 0
                dst[offset + 7] = 0
            }

            ReleaseAll -> {
                dst[offset] = 5
                dst[offset + 1] = 0
                dst[offset + 2] = 0
                dst[offset + 3] = 0
                dst[offset + 4] = 0
                dst[offset + 5] = 0
                dst[offset + 6] = 0
                dst[offset + 7] = 0
            }

            is MouseMoveAbs -> {
                dst[offset] = 6
                dst[offset + 1] = 0
                NectAdaProto.putU16Le(dst, offset + 2, xNorm.coerceIn(0, 65_535))
                NectAdaProto.putU16Le(dst, offset + 4, yNorm.coerceIn(0, 65_535))
                dst[offset + 6] = 0
                dst[offset + 7] = 0
            }

            is TouchContact -> {
                dst[offset] = 7
                dst[offset + 1] = (contactId and 0xFF).toByte()
                dst[offset + 2] = phase.value.toByte()
                dst[offset + 3] = 0
                NectAdaProto.putU16Le(dst, offset + 4, xNorm.coerceIn(0, 65_535))
                NectAdaProto.putU16Le(dst, offset + 6, yNorm.coerceIn(0, 65_535))
            }
        }
    }

    fun toBytes(): ByteArray {
        val buf = ByteArray(NectAdaProto.HID_PACKET_LEN)
        encodeInto(buf, 0)
        return buf
    }

    companion object {
        fun decode(src: ByteArray, offset: Int = 0, length: Int = src.size - offset): HidEvent? {
            if (length != NectAdaProto.HID_PACKET_LEN || offset < 0 || offset + length > src.size) {
                return null
            }
            return when (src[offset].toInt() and 0xFF) {
                1 -> MouseMove(
                    dx = NectAdaProto.getU16Le(src, offset + 2).toShort().toInt(),
                    dy = NectAdaProto.getU16Le(src, offset + 4).toShort().toInt()
                )

                2 -> {
                    val button = HidButton.fromByte(src[offset + 1]) ?: return null
                    val pressed = src[offset + 2].toInt() != 0
                    MouseButton(button = button, pressed = pressed)
                }

                3 -> MouseWheel(
                    deltaX = NectAdaProto.getU16Le(src, offset + 2).toShort().toInt(),
                    deltaY = NectAdaProto.getU16Le(src, offset + 4).toShort().toInt()
                )

                4 -> KeyEvent(
                    scan = NectAdaProto.getU16Le(src, offset + 4),
                    extended = src[offset + 1].toInt() != 0,
                    pressed = src[offset + 2].toInt() != 0
                )

                5 -> ReleaseAll

                6 -> MouseMoveAbs(
                    xNorm = NectAdaProto.getU16Le(src, offset + 2),
                    yNorm = NectAdaProto.getU16Le(src, offset + 4)
                )

                7 -> {
                    val phase = TouchPhase.fromByte(src[offset + 2]) ?: return null
                    TouchContact(
                        contactId = src[offset + 1].toInt() and 0xFF,
                        phase = phase,
                        xNorm = NectAdaProto.getU16Le(src, offset + 4),
                        yNorm = NectAdaProto.getU16Le(src, offset + 6)
                    )
                }

                else -> null
            }
        }
    }
}
