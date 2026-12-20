package com.nectada.net

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream

class NectAdaProtoTest {

    @Test
    fun mediaHeaderRoundtripMatchesRustByteLayout() {
        val hdr = NectAdaProto.MediaHeader(
            streamId = NectAdaProto.StreamId.SPEAKER_PCM,
            flags = NectAdaProto.Flags.STEREO or NectAdaProto.Flags.PCM_24BIT,
            seq = 0x1234_5678L,
            timestampUs = 987_654_321_012L
        )
        val bytes = hdr.toBytes()
        assertEquals(NectAdaProto.MEDIA_HEADER_LEN, bytes.size)
        assertEquals('N'.code.toByte(), bytes[0])
        assertEquals('A'.code.toByte(), bytes[1])
        assertEquals(1.toByte(), bytes[2])
        assertEquals(0x0A.toByte(), bytes[3])
        // Little-endian seq 0x12345678
        assertEquals(0x78.toByte(), bytes[4])
        assertEquals(0x56.toByte(), bytes[5])
        assertEquals(0x34.toByte(), bytes[6])
        assertEquals(0x12.toByte(), bytes[7])

        val decoded = NectAdaProto.MediaHeader.decode(bytes)
        assertEquals(hdr, decoded)
    }

    @Test
    fun mediaHeaderRejectsInvalidMagic() {
        val bytes = ByteArray(NectAdaProto.MEDIA_HEADER_LEN)
        bytes[0] = 'X'.code.toByte()
        bytes[1] = 'X'.code.toByte()
        bytes[2] = 1
        assertNull(NectAdaProto.MediaHeader.decode(bytes))
    }

    @Test
    fun videoFragHeaderRoundtripAndValidation() {
        val frag = NectAdaProto.VideoFragHeader(frameId = 0x0102, fragIdx = 2, fragCount = 5)
        val bytes = frag.toBytes()
        assertEquals(4, bytes.size)
        assertEquals(0x02.toByte(), bytes[0])
        assertEquals(0x01.toByte(), bytes[1])
        assertEquals(frag, NectAdaProto.VideoFragHeader.decode(bytes))

        val invalid = byteArrayOf(0, 0, 3, 3)
        assertNull(NectAdaProto.VideoFragHeader.decode(invalid))
    }

    @Test
    fun fragmentVideoFrameMatchesExpectedCountAndPayload() {
        val payload = ByteArray(4000) { (it % 251).toByte() }
        val seq = NectAdaProto.SeqCounter(10L)
        val frags = NectAdaProto.fragmentVideoFrame(
            frameId = 42,
            seqCounter = seq,
            timestampUs = 123_456L,
            isKeyframe = true,
            isHevc = false,
            annexB = payload,
            maxChunk = NectAdaProto.MAX_UDP_VIDEO_PAYLOAD
        )
        assertEquals(3, frags.size)
        assertEquals(13L, seq.next())

        val reassembled = ByteArray(payload.size)
        var cursor = 0
        for ((idx, pkt) in frags.withIndex()) {
            val mh = NectAdaProto.MediaHeader.decode(pkt, 0, pkt.size)
            assertNotNull(mh)
            assertEquals(NectAdaProto.StreamId.VIDEO_CHUNK, mh!!.streamId)
            assertEquals(NectAdaProto.Flags.END_OR_KEYFRAME, mh.flags)
            assertEquals(10L + idx, mh.seq)

            val fh = NectAdaProto.VideoFragHeader.decode(pkt, 16, pkt.size - 16)
            assertNotNull(fh)
            assertEquals(42, fh!!.frameId)
            assertEquals(idx, fh.fragIdx)
            assertEquals(3, fh.fragCount)

            val bodyLen = pkt.size - 20
            System.arraycopy(pkt, 20, reassembled, cursor, bodyLen)
            cursor += bodyLen
        }
        assertArrayEquals(payload, reassembled)
    }

    @Test
    fun controlMessageJsonMatchesSerdeSchema() {
        val cam = ControlMessage.ConfigureCamera(
            enabled = true,
            width = 1920,
            height = 1080,
            fps = 30,
            preset = VideoPreset.BALANCED,
            codec = VideoCodec.H264,
            lens = CameraLens.BACK_MAIN,
            torch = false,
            lockAeAf = true
        )
        val framed = NectAdaProto.encodeControlFrame(cam)
        val len = NectAdaProto.getU32Le(framed, 0).toInt()
        assertEquals(len + 4, framed.size)

        val json = framed.copyOfRange(4, framed.size).decodeToString()
        assertTrue(json.contains("\"type\":\"configure_camera\""))
        assertTrue(json.contains("\"preset\":\"balanced\""))
        assertTrue(json.contains("\"codec\":\"h264\""))
        assertTrue(json.contains("\"lens\":\"back_main\""))
        assertTrue(json.contains("\"lock_ae_af\":true"))

        val decoded = NectAdaProto.readControlFrame(ByteArrayInputStream(framed))
        assertEquals(cam, decoded)
    }

    @Test
    fun requestKeyframeUnitVariantRoundtrip() {
        val framed = NectAdaProto.encodeControlFrame(ControlMessage.RequestKeyframe)
        val json = framed.copyOfRange(4, framed.size).decodeToString()
        assertEquals("{\"type\":\"request_keyframe\"}", json)
        val decoded = NectAdaProto.readControlFrame(ByteArrayInputStream(framed))
        assertEquals(ControlMessage.RequestKeyframe, decoded)
    }

    @Test
    fun latencyModeTargetsMatchSpec() {
        assertEquals(12.0f, LatencyMode.ULTRA_GAME.targetBufferMs(isUsb = true), 0.001f)
        assertEquals(18.0f, LatencyMode.ULTRA_GAME.targetBufferMs(isUsb = false), 0.001f)
        assertEquals(18.0f, LatencyMode.BALANCED.targetBufferMs(isUsb = true), 0.001f)
        assertEquals(26.0f, LatencyMode.BALANCED.targetBufferMs(isUsb = false), 0.001f)
        assertEquals(28.0f, LatencyMode.STABLE.targetBufferMs(isUsb = true), 0.001f)
        assertEquals(40.0f, LatencyMode.STABLE.targetBufferMs(isUsb = false), 0.001f)
    }
}
