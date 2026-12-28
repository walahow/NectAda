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

    @Test
    fun dockMessagesJsonMatchesRustSerdeSchema() {
        val action = ControlMessage.DockActionMessage(DockAction.MEDIA_PLAY_PAUSE)
        val actionFramed = NectAdaProto.encodeControlFrame(action)
        val actionJson = actionFramed.copyOfRange(4, actionFramed.size).decodeToString()
        assertTrue(actionJson.contains("\"type\":\"dock_action\""))
        assertTrue(actionJson.contains("\"action\":\"media_play_pause\""))
        assertEquals(action, NectAdaProto.readControlFrame(ByteArrayInputStream(actionFramed)))

        val hd2 = ControlMessage.DockActionMessage(DockAction.HD2_REINFORCE_ARROWS)
        val hd2Framed = NectAdaProto.encodeControlFrame(hd2)
        val hd2Json = hd2Framed.copyOfRange(4, hd2Framed.size).decodeToString()
        assertTrue(hd2Json.contains("\"action\":\"hd2_reinforce_arrows\""))
        assertEquals(hd2, NectAdaProto.readControlFrame(ByteArrayInputStream(hd2Framed)))

        val runStrat = ControlMessage.RunStratagem(
            sequence = listOf(StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.DOWN),
            useArrows = true
        )
        val rsFramed = NectAdaProto.encodeControlFrame(runStrat)
        val rsJson = rsFramed.copyOfRange(4, rsFramed.size).decodeToString()
        assertTrue(rsJson.contains("\"type\":\"run_stratagem\""))
        assertTrue(rsJson.contains("\"use_arrows\":true"))
        assertEquals(runStrat, NectAdaProto.readControlFrame(ByteArrayInputStream(rsFramed)))

        val state = ControlMessage.DockState(
            speakerEnabled = true,
            micEnabled = false,
            cameraEnabled = true,
            torchEnabled = false,
            lens = CameraLens.FRONT,
            mediaSource = "YT MUSIC",
            mediaTitle = "Instant Crush",
            mediaArtist = "Daft Punk",
            mediaPlaying = true,
            clipboardKind = ClipboardKind.TEXT,
            clipboardPreview = "hello dock"
        )
        val stateFramed = NectAdaProto.encodeControlFrame(state)
        val stateJson = stateFramed.copyOfRange(4, stateFramed.size).decodeToString()
        assertTrue(stateJson.contains("\"type\":\"dock_state\""))
        assertTrue(stateJson.contains("\"clipboard_kind\":\"text\""))
        assertTrue(stateJson.contains("\"media_playing\":true"))
        assertEquals(state, NectAdaProto.readControlFrame(ByteArrayInputStream(stateFramed)))
    }

    @Test
    fun customDockMacrosJsonMatchesRustSerdeSchema() {
        val sync = ControlMessage.SyncDockMacros(
            macros = listOf(
                DockMacroButton(
                    id = "preset-snip",
                    label = "SNIP",
                    sublabel = "WIN+SHIFT+S",
                    accent = DockMacroAccent.NEUTRAL
                ),
                DockMacroButton(
                    id = "custom-discord-mute",
                    label = "DISCORD",
                    sublabel = "CTRL+SHIFT+M",
                    accent = DockMacroAccent.LIVE
                ),
                DockMacroButton(
                    id = "preset-lock",
                    label = "LOCK PC",
                    sublabel = "WIN+L",
                    accent = DockMacroAccent.AMBER
                ),
                DockMacroButton(
                    id = "custom-hd2",
                    label = "HELLDIVERS",
                    sublabel = "LAUNCH",
                    accent = DockMacroAccent.GOLD
                )
            )
        )
        val syncFramed = NectAdaProto.encodeControlFrame(sync)
        val syncJson = syncFramed.copyOfRange(4, syncFramed.size).decodeToString()
        assertTrue(syncJson.contains("\"type\":\"sync_dock_macros\""))
        assertTrue(syncJson.contains("\"accent\":\"neutral\""))
        assertTrue(syncJson.contains("\"accent\":\"live\""))
        assertTrue(syncJson.contains("\"accent\":\"amber\""))
        assertTrue(syncJson.contains("\"accent\":\"gold\""))
        assertEquals(sync, NectAdaProto.readControlFrame(ByteArrayInputStream(syncFramed)))

        // Minimal Rust payload with omitted default fields (sublabel & accent)
        val minimalSyncJson =
            """{"type":"sync_dock_macros","macros":[{"id":"m1","label":"MUTE"}]}"""
        val decodedMinimal = NectAdaProto.decodeControlPayload(minimalSyncJson.encodeToByteArray())
        assertEquals(
            ControlMessage.SyncDockMacros(
                listOf(DockMacroButton(id = "m1", label = "MUTE", sublabel = "", accent = DockMacroAccent.NEUTRAL))
            ),
            decodedMinimal
        )

        val runMacro = ControlMessage.RunCustomMacro(id = "custom-discord-mute")
        val runFramed = NectAdaProto.encodeControlFrame(runMacro)
        val runJson = runFramed.copyOfRange(4, runFramed.size).decodeToString()
        assertTrue(runJson.contains("\"type\":\"run_custom_macro\""))
        assertTrue(runJson.contains("\"id\":\"custom-discord-mute\""))
        assertEquals(runMacro, NectAdaProto.readControlFrame(ByteArrayInputStream(runFramed)))

        // Default presets match Rust built-ins
        val defaults = defaultDockMacroButtons()
        assertEquals(6, defaults.size)
        assertEquals("preset-escape", defaults[0].id)
        assertEquals("preset-lock", defaults[5].id)
        assertEquals(DockMacroAccent.AMBER, defaults[5].accent)
    }

    @Test
    fun authInitAndAuthOkAppVersionRoundtripAndBackwardCompatibility() {
        val initWithVersion = ControlMessage.AuthInit(
            protocolVersion = 2,
            clientId = "pc-client-01",
            hostName = "WORKSTATION",
            clientEphPub = "AAAA",
            clientNonce = "BBBB",
            hasPsk = true,
            appVersion = "0.2.0"
        )
        val initFramed = NectAdaProto.encodeControlFrame(initWithVersion)
        val initJson = initFramed.copyOfRange(4, initFramed.size).decodeToString()
        assertTrue(initJson.contains("\"type\":\"auth_init\""))
        assertTrue(initJson.contains("\"app_version\":\"0.2.0\""))
        assertEquals(initWithVersion, NectAdaProto.readControlFrame(ByteArrayInputStream(initFramed)))

        // Legacy peer omitting app_version must decode cleanly as null
        val legacyInitJson =
            """{"type":"auth_init","protocol_version":2,"client_id":"pc-client-01","host_name":"OLDPC","client_eph_pub":"AAAA","client_nonce":"BBBB","has_psk":false}"""
        val legacyInit = NectAdaProto.decodeControlPayload(legacyInitJson.encodeToByteArray())
        assertTrue(legacyInit is ControlMessage.AuthInit)
        assertNull((legacyInit as ControlMessage.AuthInit).appVersion)

        val okWithVersion = ControlMessage.AuthOk(
            serverProof = "CCCC",
            deviceName = "Infinix X6886",
            androidApi = 36L,
            nativeSampleRate = 48_000L,
            nativeBurstFrames = 192L,
            speakerUdpPort = 49201,
            upstreamUdpPort = 49202,
            appVersion = "0.1.0"
        )
        val okFramed = NectAdaProto.encodeControlFrame(okWithVersion)
        val okJson = okFramed.copyOfRange(4, okFramed.size).decodeToString()
        assertTrue(okJson.contains("\"type\":\"auth_ok\""))
        assertTrue(okJson.contains("\"app_version\":\"0.1.0\""))
        assertEquals(okWithVersion, NectAdaProto.readControlFrame(ByteArrayInputStream(okFramed)))

        // Legacy peer omitting app_version in AuthOk must decode cleanly as null
        val legacyOkJson =
            """{"type":"auth_ok","server_proof":"CCCC","device_name":"Phone","android_api":35,"native_sample_rate":48000,"native_burst_frames":192,"speaker_udp_port":49201,"upstream_udp_port":49202}"""
        val legacyOk = NectAdaProto.decodeControlPayload(legacyOkJson.encodeToByteArray())
        assertTrue(legacyOk is ControlMessage.AuthOk)
        assertNull((legacyOk as ControlMessage.AuthOk).appVersion)
    }
}
