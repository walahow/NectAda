package com.nectada.net

import java.math.BigInteger
import java.nio.charset.StandardCharsets
import java.security.AlgorithmParameters
import java.security.KeyFactory
import java.security.KeyPair
import java.security.KeyPairGenerator
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import java.security.spec.ECParameterSpec
import java.security.spec.ECPoint
import java.security.spec.ECPublicKeySpec
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyAgreement
import javax.crypto.Mac
import javax.crypto.SecretKeyFactory
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.PBEKeySpec
import javax.crypto.spec.SecretKeySpec

/**
 * Exact Kotlin/JCA mirror of `crates/nectada-proto/src/crypto.rs` (Protocol v2):
 * - Ephemeral P-256 ECDH (`secp256r1`, 65-byte uncompressed SEC1 points)
 * - PBKDF2-HMAC-SHA256 (100,000 iterations) for 6-digit Pairing PINs
 * - HKDF-SHA256 transcript-bound key derivation
 * - Constant-time HMAC-SHA256 mutual proofs
 * - AES-256-GCM authenticated encryption for Control TCP & UDP/TCP Media packets
 * - 64-packet per-stream anti-replay sliding window
 */
object NectAdaCrypto {
    const val GCM_TAG_LEN: Int = 16
    const val GCM_TAG_BITS: Int = 128
    const val NONCE_LEN: Int = 12
    const val KEY_LEN: Int = 32
    const val RANDOM_NONCE_LEN: Int = 16
    const val P256_UNCOMPRESSED_PUB_LEN: Int = 65
    const val PBKDF2_ITERATIONS: Int = 100_000

    const val DIR_CLIENT_TO_SERVER: Byte = 1
    const val DIR_SERVER_TO_CLIENT: Byte = 2

    private val secureRandom = SecureRandom()

    fun randomBytes(len: Int): ByteArray = ByteArray(len).also { secureRandom.nextBytes(it) }

    fun generateHexId(): String {
        val bytes = randomBytes(16)
        val sb = StringBuilder(32)
        for (b in bytes) {
            sb.append(String.format("%02x", b.toInt() and 0xFF))
        }
        return sb.toString()
    }

    fun generateSixDigitPin(): String {
        val n = secureRandom.nextInt(1_000_000)
        return String.format("%06d", n)
    }

    fun b64Encode(bytes: ByteArray): String = Base64.getEncoder().encodeToString(bytes)

    fun b64Decode(s: String): ByteArray = Base64.getDecoder().decode(s.trim())

    class EphemeralKeyPair private constructor(
        private val keyPair: KeyPair,
        val publicUncompressed: ByteArray
    ) {
        val publicB64: String
            get() = b64Encode(publicUncompressed)

        fun diffieHellman(peerPub: ByteArray): ByteArray {
            require(peerPub.size == P256_UNCOMPRESSED_PUB_LEN && peerPub[0] == 0x04.toByte()) {
                "Invalid P-256 uncompressed public key"
            }
            val x = BigInteger(1, peerPub.copyOfRange(1, 33))
            val y = BigInteger(1, peerPub.copyOfRange(33, 65))
            val params = AlgorithmParameters.getInstance("EC").apply {
                init(ECGenParameterSpec("secp256r1"))
            }.getParameterSpec(ECParameterSpec::class.java)

            val peerSpec = ECPublicKeySpec(ECPoint(x, y), params)
            val peerKey = KeyFactory.getInstance("EC").generatePublic(peerSpec)

            val ka = KeyAgreement.getInstance("ECDH")
            ka.init(keyPair.private)
            ka.doPhase(peerKey, true)
            val raw = ka.generateSecret()
            return toFixedUnsigned32(raw)
        }

        companion object {
            fun generate(): EphemeralKeyPair {
                val kpg = KeyPairGenerator.getInstance("EC")
                kpg.initialize(ECGenParameterSpec("secp256r1"), secureRandom)
                val kp = kpg.generateKeyPair()
                val ecPub = kp.public as ECPublicKey
                val out = ByteArray(P256_UNCOMPRESSED_PUB_LEN)
                out[0] = 0x04
                val xBytes = toFixedUnsigned32(ecPub.w.affineX.toByteArray())
                val yBytes = toFixedUnsigned32(ecPub.w.affineY.toByteArray())
                System.arraycopy(xBytes, 0, out, 1, 32)
                System.arraycopy(yBytes, 0, out, 33, 32)
                return EphemeralKeyPair(kp, out)
            }
        }
    }

    private fun toFixedUnsigned32(src: ByteArray): ByteArray {
        val out = ByteArray(32)
        if (src.size == 32) {
            System.arraycopy(src, 0, out, 0, 32)
        } else if (src.size > 32) {
            // Strip leading sign byte(s) from BigInteger.toByteArray()
            System.arraycopy(src, src.size - 32, out, 0, 32)
        } else {
            System.arraycopy(src, 0, out, 32 - src.size, src.size)
        }
        return out
    }

    fun derivePinCredential(pin: String, deviceId: String, serverNonce: ByteArray): ByteArray {
        require(serverNonce.size == RANDOM_NONCE_LEN)
        val prefix = "nectada-v2-pin:".toByteArray(StandardCharsets.UTF_8)
        val devBytes = deviceId.toByteArray(StandardCharsets.UTF_8)
        val salt = ByteArray(prefix.size + devBytes.size + serverNonce.size)
        System.arraycopy(prefix, 0, salt, 0, prefix.size)
        System.arraycopy(devBytes, 0, salt, prefix.size, devBytes.size)
        System.arraycopy(serverNonce, 0, salt, prefix.size + devBytes.size, serverNonce.size)

        val spec = PBEKeySpec(pin.trim().toCharArray(), salt, PBKDF2_ITERATIONS, 256)
        return SecretKeyFactory.getInstance("PBKDF2WithHmacSHA256").generateSecret(spec).encoded
    }

    fun computeTranscriptHash(
        clientId: String,
        deviceId: String,
        clientEphPub: ByteArray,
        serverEphPub: ByteArray,
        clientNonce: ByteArray,
        serverNonce: ByteArray
    ): ByteArray {
        val md = MessageDigest.getInstance("SHA-256")
        md.update("nectada-v2-transcript|".toByteArray(StandardCharsets.UTF_8))
        md.update(clientId.toByteArray(StandardCharsets.UTF_8))
        md.update("|".toByteArray(StandardCharsets.UTF_8))
        md.update(deviceId.toByteArray(StandardCharsets.UTF_8))
        md.update("|".toByteArray(StandardCharsets.UTF_8))
        md.update(clientEphPub)
        md.update(serverEphPub)
        md.update(clientNonce)
        md.update(serverNonce)
        return md.digest()
    }

    private fun hmacSha256(key: ByteArray, vararg parts: ByteArray): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(key, "HmacSHA256"))
        for (p in parts) {
            mac.update(p)
        }
        return mac.doFinal()
    }

    private fun hkdfExtract(salt: ByteArray, ikm: ByteArray): ByteArray = hmacSha256(salt, ikm)

    private fun hkdfExpand(prk: ByteArray, info: String, length: Int): ByteArray {
        require(length in 1..32) { "single-block HKDF-SHA256 expand only" }
        val block = hmacSha256(prk, info.toByteArray(StandardCharsets.UTF_8), byteArrayOf(1))
        return block.copyOf(length)
    }

    class SessionKeys(
        val transcriptHash: ByteArray,
        val clientProofKey: ByteArray,
        val serverProofKey: ByteArray,
        val ctrlC2sKey: ByteArray,
        val ctrlS2cKey: ByteArray,
        val mediaC2sKey: ByteArray,
        val mediaS2cKey: ByteArray,
        val sessionId: Long, // unsigned 32-bit value
        val nextPsk: ByteArray
    ) {
        fun clientProof(): ByteArray =
            hmacSha256(clientProofKey, transcriptHash, "client".toByteArray(StandardCharsets.UTF_8))

        fun serverProof(): ByteArray =
            hmacSha256(serverProofKey, transcriptHash, "server".toByteArray(StandardCharsets.UTF_8))

        fun verifyClientProof(candidate: ByteArray): Boolean =
            candidate.size == 32 && MessageDigest.isEqual(clientProof(), candidate)

        fun verifyServerProof(candidate: ByteArray): Boolean =
            candidate.size == 32 && MessageDigest.isEqual(serverProof(), candidate)

        companion object {
            fun derive(ecdhShared: ByteArray, credential: ByteArray, transcriptHash: ByteArray): SessionKeys {
                require(ecdhShared.size == 32 && credential.size == 32 && transcriptHash.size == 32)
                val ikm = ByteArray(64)
                System.arraycopy(ecdhShared, 0, ikm, 0, 32)
                System.arraycopy(credential, 0, ikm, 32, 32)

                val prk = hkdfExtract(transcriptHash, ikm)
                val sidBytes = hkdfExpand(prk, "nectada-v2-session-id", 4)
                val sid = NectAdaProto.getU32Le(sidBytes, 0)

                return SessionKeys(
                    transcriptHash = transcriptHash.copyOf(),
                    clientProofKey = hkdfExpand(prk, "nectada-v2-client-proof", 32),
                    serverProofKey = hkdfExpand(prk, "nectada-v2-server-proof", 32),
                    ctrlC2sKey = hkdfExpand(prk, "nectada-v2-ctrl-c2s", 32),
                    ctrlS2cKey = hkdfExpand(prk, "nectada-v2-ctrl-s2c", 32),
                    mediaC2sKey = hkdfExpand(prk, "nectada-v2-media-c2s", 32),
                    mediaS2cKey = hkdfExpand(prk, "nectada-v2-media-s2c", 32),
                    sessionId = sid,
                    nextPsk = hkdfExpand(prk, "nectada-v2-psk", 32)
                )
            }
        }
    }

    class ControlCipher(
        key: ByteArray,
        private val sessionId: Long,
        private val direction: Byte
    ) {
        private val keySpec = SecretKeySpec(key, "AES")
        private var cipher: Cipher = Cipher.getInstance("AES/GCM/NoPadding")
        private val nonceBuf = ByteArray(NONCE_LEN)
        private val seqLeBuf = ByteArray(8)
        private val aadBuf = ByteArray(8)
        private var seq: Long = 0L

        private fun fillNonce(s: Long) {
            NectAdaProto.putU32Le(nonceBuf, 0, sessionId)
            nonceBuf[4] = direction
            NectAdaProto.putU64Le(seqLeBuf, 0, s)
            System.arraycopy(seqLeBuf, 0, nonceBuf, 5, 7)
        }

        fun encrypt(plaintext: ByteArray): ByteArray {
            check(seq < (1L shl 56) - 1L) { "Control sequence exhausted" }
            val curSeq = seq
            fillNonce(curSeq)
            NectAdaProto.putU64Le(aadBuf, 0, curSeq)
            val ct = try {
                cipher.init(Cipher.ENCRYPT_MODE, keySpec, GCMParameterSpec(GCM_TAG_BITS, nonceBuf))
                cipher.updateAAD(aadBuf)
                cipher.doFinal(plaintext)
            } catch (e: Exception) {
                cipher = Cipher.getInstance("AES/GCM/NoPadding")
                throw e
            }
            seq += 1L
            return ct
        }

        fun decrypt(ciphertext: ByteArray): ByteArray {
            check(seq < (1L shl 56) - 1L) { "Control sequence exhausted" }
            require(ciphertext.size >= GCM_TAG_LEN) { "Ciphertext too short" }
            val curSeq = seq
            fillNonce(curSeq)
            NectAdaProto.putU64Le(aadBuf, 0, curSeq)
            val pt = try {
                cipher.init(Cipher.DECRYPT_MODE, keySpec, GCMParameterSpec(GCM_TAG_BITS, nonceBuf))
                cipher.updateAAD(aadBuf)
                cipher.doFinal(ciphertext)
            } catch (e: Exception) {
                cipher = Cipher.getInstance("AES/GCM/NoPadding")
                throw e
            }
            seq += 1L
            return pt
        }
    }

    class ReplayWindow {
        private var initialized = false
        private var maxSeq: Long = 0L // unsigned u32 in 0..0xFFFFFFFF
        private var bitmap: Long = 0L

        fun checkAndRecord(seq: Long): Boolean {
            val s = seq and 0xFFFF_FFFFL
            if (!initialized) {
                initialized = true
                maxSeq = s
                bitmap = 1L
                return true
            }
            if (s == maxSeq) return false
            val ahead = (s - maxSeq) and 0xFFFF_FFFFL
            if (ahead < 0x8000_0000L) {
                bitmap = if (ahead >= 64L) 1L else (bitmap shl ahead.toInt()) or 1L
                maxSeq = s
                return true
            } else {
                val behind = (maxSeq - s) and 0xFFFF_FFFFL
                if (behind >= 64L) return false
                val bit = 1L shl behind.toInt()
                if ((bitmap and bit) != 0L) return false
                bitmap = bitmap or bit
                return true
            }
        }
    }

    data class OpenedMediaPacket(
        val header: NectAdaProto.MediaHeader,
        val payload: ByteArray
    )

    /**
     * Reusable mutable holder populated by [MediaCipher.openInto] to avoid per-packet allocations
     * on the 250 Hz speaker RX loop.
     */
    class MutableMediaHeader(
        var streamId: NectAdaProto.StreamId = NectAdaProto.StreamId.SPEAKER_PCM,
        var flags: Int = 0,
        var seq: Long = 0L,
        var timestampUs: Long = 0L,
        var payloadLen: Int = 0
    )

    /**
     * Thread-safe, zero-allocation AES-256-GCM media cipher.
     * - TX uses a per-thread reusable [Cipher] + nonce buffer so Mic TX, Video TX, and PONG TX
     *   never contend on a shared lock and never call `Cipher.getInstance()` per packet.
     * - RX uses a dedicated reusable [Cipher] + nonce buffer guarded by `rxLock` alongside the
     *   per-stream 64-packet anti-replay windows.
     */
    class MediaCipher private constructor(
        txKey: ByteArray,
        rxKey: ByteArray,
        val sessionId: Long,
        private val txDir: Byte,
        private val rxDir: Byte
    ) {
        private class TxLane(
            var cipher: Cipher = Cipher.getInstance("AES/GCM/NoPadding"),
            val nonce: ByteArray = ByteArray(NONCE_LEN)
        )

        private val txKeySpec = SecretKeySpec(txKey, "AES")
        private val rxKeySpec = SecretKeySpec(rxKey, "AES")
        private val txLane = object : ThreadLocal<TxLane>() {
            override fun initialValue(): TxLane = TxLane()
        }
        private val rxLock = Any()
        private var rxCipher: Cipher = Cipher.getInstance("AES/GCM/NoPadding")
        private val rxNonce = ByteArray(NONCE_LEN)
        private val replayWindows = Array(6) { ReplayWindow() }

        private fun fillMediaNonce(dst: ByteArray, direction: Byte, streamId: Int, seq: Long) {
            NectAdaProto.putU32Le(dst, 0, sessionId)
            dst[4] = direction
            dst[5] = (streamId and 0xFF).toByte()
            dst[6] = 0
            dst[7] = 0
            NectAdaProto.putU32Le(dst, 8, seq)
        }

        /**
         * Zero-allocation AEAD seal directly into [dst] starting at [dstOff].
         * Writes `[16B MediaHeader][ciphertext + 16B tag]` and returns total sealed length
         * (`16 + plaintextLen + 16`).
         */
        fun sealInto(
            header: NectAdaProto.MediaHeader,
            plaintext: ByteArray,
            plaintextOff: Int,
            plaintextLen: Int,
            dst: ByteArray,
            dstOff: Int = 0
        ): Int {
            require(plaintextOff >= 0 && plaintextLen >= 0 && plaintextOff + plaintextLen <= plaintext.size) {
                "Invalid plaintext slice ($plaintextOff..+${plaintextLen} in ${plaintext.size})"
            }
            val totalNeeded = NectAdaProto.MEDIA_HEADER_LEN + plaintextLen + GCM_TAG_LEN
            require(dstOff >= 0 && dstOff + totalNeeded <= dst.size) {
                "Destination buffer too small (need $totalNeeded at $dstOff, size=${dst.size})"
            }

            header.encodeInto(dst, dstOff)
            val lane = txLane.get()!!
            fillMediaNonce(lane.nonce, txDir, header.streamId.value, header.seq)
            val ctLen = try {
                lane.cipher.init(Cipher.ENCRYPT_MODE, txKeySpec, GCMParameterSpec(GCM_TAG_BITS, lane.nonce))
                lane.cipher.updateAAD(dst, dstOff, NectAdaProto.MEDIA_HEADER_LEN)
                lane.cipher.doFinal(
                    plaintext,
                    plaintextOff,
                    plaintextLen,
                    dst,
                    dstOff + NectAdaProto.MEDIA_HEADER_LEN
                )
            } catch (e: Exception) {
                lane.cipher = Cipher.getInstance("AES/GCM/NoPadding")
                throw e
            }
            return NectAdaProto.MEDIA_HEADER_LEN + ctLen
        }

        /**
         * Zero-allocation seal of an already-assembled `[16B MediaHeader][plaintext payload]`
         * directly into [dst] starting at [dstOff] without allocating `MediaHeader` or copying payload.
         */
        fun sealRawInto(
            rawPacket: ByteArray,
            rawLen: Int,
            dst: ByteArray,
            dstOff: Int = 0
        ): Int {
            if (rawLen < NectAdaProto.MEDIA_HEADER_LEN || rawLen > rawPacket.size ||
                rawPacket[0] != NectAdaProto.MAGIC_0 || rawPacket[1] != NectAdaProto.MAGIC_1
            ) {
                throw IllegalArgumentException("Invalid MediaHeader")
            }
            val streamId = NectAdaProto.StreamId.fromByte(rawPacket[2])
                ?: throw IllegalArgumentException("Invalid MediaHeader")
            val seq = NectAdaProto.getU32Le(rawPacket, 4)
            val payloadLen = rawLen - NectAdaProto.MEDIA_HEADER_LEN
            val totalNeeded = rawLen + GCM_TAG_LEN
            require(dstOff >= 0 && dstOff + totalNeeded <= dst.size) {
                "Destination buffer too small (need $totalNeeded at $dstOff, size=${dst.size})"
            }

            System.arraycopy(rawPacket, 0, dst, dstOff, NectAdaProto.MEDIA_HEADER_LEN)
            val lane = txLane.get()!!
            fillMediaNonce(lane.nonce, txDir, streamId.value, seq)
            val ctLen = try {
                lane.cipher.init(Cipher.ENCRYPT_MODE, txKeySpec, GCMParameterSpec(GCM_TAG_BITS, lane.nonce))
                lane.cipher.updateAAD(rawPacket, 0, NectAdaProto.MEDIA_HEADER_LEN)
                lane.cipher.doFinal(
                    rawPacket,
                    NectAdaProto.MEDIA_HEADER_LEN,
                    payloadLen,
                    dst,
                    dstOff + NectAdaProto.MEDIA_HEADER_LEN
                )
            } catch (e: Exception) {
                lane.cipher = Cipher.getInstance("AES/GCM/NoPadding")
                throw e
            }
            return NectAdaProto.MEDIA_HEADER_LEN + ctLen
        }

        /**
         * Zero-allocation AEAD verify + decrypt + anti-replay check straight into [dstPlain].
         * On success, fills [outHeader] and returns decrypted plaintext length (`>= 0`).
         * On malformed header, auth failure, insufficient buffer, or replay, returns `-1`.
         */
        fun openInto(
            wirePacket: ByteArray,
            wireLen: Int,
            dstPlain: ByteArray,
            dstOff: Int = 0,
            outHeader: MutableMediaHeader
        ): Int {
            if (wireLen < NectAdaProto.MEDIA_HEADER_LEN + GCM_TAG_LEN || wireLen > wirePacket.size) {
                return -1
            }
            if (wirePacket[0] != NectAdaProto.MAGIC_0 || wirePacket[1] != NectAdaProto.MAGIC_1) {
                return -1
            }
            val streamId = NectAdaProto.StreamId.fromByte(wirePacket[2]) ?: return -1
            val flags = wirePacket[3].toInt() and 0xFF
            val seq = NectAdaProto.getU32Le(wirePacket, 4)
            val timestampUs = NectAdaProto.getU64Le(wirePacket, 8)
            val expectedPlainLen = wireLen - NectAdaProto.MEDIA_HEADER_LEN - GCM_TAG_LEN
            if (dstOff < 0 || dstOff + expectedPlainLen > dstPlain.size) {
                return -1
            }

            return synchronized(rxLock) {
                fillMediaNonce(rxNonce, rxDir, streamId.value, seq)
                val ptLen = try {
                    rxCipher.init(Cipher.DECRYPT_MODE, rxKeySpec, GCMParameterSpec(GCM_TAG_BITS, rxNonce))
                    rxCipher.updateAAD(wirePacket, 0, NectAdaProto.MEDIA_HEADER_LEN)
                    rxCipher.doFinal(
                        wirePacket,
                        NectAdaProto.MEDIA_HEADER_LEN,
                        wireLen - NectAdaProto.MEDIA_HEADER_LEN,
                        dstPlain,
                        dstOff
                    )
                } catch (_: Exception) {
                    rxCipher = Cipher.getInstance("AES/GCM/NoPadding")
                    return -1
                }

                val idx = streamId.value.coerceIn(0, replayWindows.lastIndex)
                if (!replayWindows[idx].checkAndRecord(seq)) {
                    return -1
                }
                outHeader.streamId = streamId
                outHeader.flags = flags
                outHeader.seq = seq
                outHeader.timestampUs = timestampUs
                outHeader.payloadLen = ptLen
                ptLen
            }
        }

        /** Seal `[16B MediaHeader][plaintext payload]` -> `[16B MediaHeader][ciphertext + 16B tag]`. */
        fun sealPacket(header: NectAdaProto.MediaHeader, plaintextPayload: ByteArray): ByteArray {
            val out = ByteArray(NectAdaProto.MEDIA_HEADER_LEN + plaintextPayload.size + GCM_TAG_LEN)
            val written = sealInto(header, plaintextPayload, 0, plaintextPayload.size, out, 0)
            return if (written == out.size) out else out.copyOf(written)
        }

        /** Seal an already-assembled plaintext packet `[16B MediaHeader][plaintext payload]`. */
        fun sealRawPacket(rawPacket: ByteArray, length: Int = rawPacket.size): ByteArray {
            val out = ByteArray(length + GCM_TAG_LEN)
            val written = sealRawInto(rawPacket, length, out, 0)
            return if (written == out.size) out else out.copyOf(written)
        }

        /** Verify AES-256-GCM tag + AAD + anti-replay window and return decrypted payload. */
        fun openPacket(wirePacket: ByteArray, length: Int = wirePacket.size): OpenedMediaPacket? {
            if (length < NectAdaProto.MEDIA_HEADER_LEN + GCM_TAG_LEN || length > wirePacket.size) {
                return null
            }
            val ptBuf = ByteArray(length - NectAdaProto.MEDIA_HEADER_LEN - GCM_TAG_LEN)
            val outHdr = MutableMediaHeader()
            val ptLen = openInto(wirePacket, length, ptBuf, 0, outHdr)
            if (ptLen < 0) return null
            val payload = if (ptLen == ptBuf.size) ptBuf else ptBuf.copyOf(ptLen)
            val header = NectAdaProto.MediaHeader(
                streamId = outHdr.streamId,
                flags = outHdr.flags,
                seq = outHdr.seq,
                timestampUs = outHdr.timestampUs
            )
            return OpenedMediaPacket(header, payload)
        }

        companion object {
            fun newServer(keys: SessionKeys): MediaCipher = MediaCipher(
                txKey = keys.mediaS2cKey,
                rxKey = keys.mediaC2sKey,
                sessionId = keys.sessionId,
                txDir = DIR_SERVER_TO_CLIENT,
                rxDir = DIR_CLIENT_TO_SERVER
            )

            fun newClient(keys: SessionKeys): MediaCipher = MediaCipher(
                txKey = keys.mediaC2sKey,
                rxKey = keys.mediaS2cKey,
                sessionId = keys.sessionId,
                txDir = DIR_CLIENT_TO_SERVER,
                rxDir = DIR_SERVER_TO_CLIENT
            )
        }
    }
}
