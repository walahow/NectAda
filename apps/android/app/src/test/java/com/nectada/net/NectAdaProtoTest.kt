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

    @Test
    fun hidEventRoundtripAndExactWireByteLayout() {
        // StreamId.HID_INPUT = 6, DISPLAY_VIDEO = 7
        assertEquals(NectAdaProto.StreamId.HID_INPUT, NectAdaProto.StreamId.fromByte(6))
        assertEquals(NectAdaProto.StreamId.DISPLAY_VIDEO, NectAdaProto.StreamId.fromByte(7))
        assertNull(NectAdaProto.StreamId.fromByte(8))
        val hidHdr = NectAdaProto.MediaHeader(
            streamId = NectAdaProto.StreamId.HID_INPUT,
            flags = 0,
            seq = 7L,
            timestampUs = 42_000L
        )
        val hdrBytes = hidHdr.toBytes()
        assertEquals(6.toByte(), hdrBytes[2])
        assertEquals(hidHdr, NectAdaProto.MediaHeader.decode(hdrBytes))

        // 1. MouseMove with negative dx and positive dy
        val move = HidEvent.MouseMove(dx = -15, dy = 320)
        val moveBytes = move.toBytes()
        assertEquals(NectAdaProto.HID_PACKET_LEN, moveBytes.size)
        assertArrayEquals(
            byteArrayOf(1, 0, 0xF1.toByte(), 0xFF.toByte(), 0x40, 0x01, 0, 0),
            moveBytes
        )
        assertEquals(move, HidEvent.decode(moveBytes))

        // Clamping to signed 16-bit bounds
        val clampedMove = HidEvent.MouseMove(dx = -40_000, dy = 40_000)
        assertEquals(
            HidEvent.MouseMove(dx = -32_768, dy = 32_767),
            HidEvent.decode(clampedMove.toBytes())
        )

        // 2. MouseButton (all 5 buttons + pressed/released)
        val expectedButtons = listOf(
            HidButton.LEFT to 1,
            HidButton.RIGHT to 2,
            HidButton.MIDDLE to 3,
            HidButton.X1 to 4,
            HidButton.X2 to 5
        )
        for ((btn, code) in expectedButtons) {
            assertEquals(btn, HidButton.fromByte(code.toByte()))
            val down = HidEvent.MouseButton(btn, pressed = true)
            assertArrayEquals(byteArrayOf(2, code.toByte(), 1, 0, 0, 0, 0, 0), down.toBytes())
            assertEquals(down, HidEvent.decode(down.toBytes()))

            val up = HidEvent.MouseButton(btn, pressed = false)
            assertArrayEquals(byteArrayOf(2, code.toByte(), 0, 0, 0, 0, 0, 0), up.toBytes())
            assertEquals(up, HidEvent.decode(up.toBytes()))
        }
        assertNull(HidButton.fromByte(0))
        assertNull(HidButton.fromByte(6))

        // 3. MouseWheel with negative deltaX and positive deltaY
        val wheel = HidEvent.MouseWheel(deltaX = -120, deltaY = 120)
        val wheelBytes = wheel.toBytes()
        assertArrayEquals(
            byteArrayOf(3, 0, 0x88.toByte(), 0xFF.toByte(), 0x78, 0x00, 0, 0),
            wheelBytes
        )
        assertEquals(wheel, HidEvent.decode(wheelBytes))

        // 4. KeyEvent: extended Up arrow (0x48) down + non-extended 'A' (0x1E) up
        val upArrow = HidEvent.KeyEvent(scan = 0x48, extended = true, pressed = true)
        val upArrowBytes = upArrow.toBytes()
        assertArrayEquals(byteArrayOf(4, 1, 1, 0, 0x48, 0x00, 0, 0), upArrowBytes)
        assertEquals(upArrow, HidEvent.decode(upArrowBytes))

        val keyAUp = HidEvent.KeyEvent(scan = 0x1E, extended = false, pressed = false)
        assertArrayEquals(byteArrayOf(4, 0, 0, 0, 0x1E, 0x00, 0, 0), keyAUp.toBytes())
        assertEquals(keyAUp, HidEvent.decode(keyAUp.toBytes()))

        // 5. ReleaseAll
        val releaseAllBytes = HidEvent.ReleaseAll.toBytes()
        assertArrayEquals(byteArrayOf(5, 0, 0, 0, 0, 0, 0, 0), releaseAllBytes)
        assertEquals(HidEvent.ReleaseAll, HidEvent.decode(releaseAllBytes))

        // Non-zero offset encodeInto + decode slice
        val scratch = ByteArray(24)
        upArrow.encodeInto(scratch, 8)
        assertEquals(upArrow, HidEvent.decode(scratch, offset = 8, length = NectAdaProto.HID_PACKET_LEN))
    }

    @Test
    fun hidEventRejectsInvalidLengthKindAndButton() {
        // Short & oversized payloads
        assertNull(HidEvent.decode(ByteArray(NectAdaProto.HID_PACKET_LEN - 1)))
        assertNull(HidEvent.decode(ByteArray(NectAdaProto.HID_PACKET_LEN + 1)))
        assertNull(HidEvent.decode(ByteArray(16), offset = -1, length = NectAdaProto.HID_PACKET_LEN))
        assertNull(HidEvent.decode(ByteArray(10), offset = 4, length = NectAdaProto.HID_PACKET_LEN))

        // Unknown kinds & invalid touch phase
        assertNull(HidEvent.decode(byteArrayOf(0, 0, 0, 0, 0, 0, 0, 0)))
        assertNull(HidEvent.decode(byteArrayOf(7, 0, 0, 0, 0, 0, 0, 0)))
        assertNull(HidEvent.decode(byteArrayOf(8, 0, 0, 0, 0, 0, 0, 0)))

        // Invalid MouseButton code
        assertNull(HidEvent.decode(byteArrayOf(2, 0, 1, 0, 0, 0, 0, 0)))
        assertNull(HidEvent.decode(byteArrayOf(2, 6, 1, 0, 0, 0, 0, 0)))
    }

    @Test
    fun inputTextControlMessageJsonMatchesRustSerdeSchema() {
        val msg = ControlMessage.InputText(text = "hello world! 123")
        val framed = NectAdaProto.encodeControlFrame(msg)
        val json = framed.copyOfRange(4, framed.size).decodeToString()
        assertEquals("""{"type":"input_text","text":"hello world! 123"}""", json)
        val decoded = NectAdaProto.readControlFrame(ByteArrayInputStream(framed))
        assertEquals(msg, decoded)
    }

    @Test
    fun mouseMoveAbsRoundtripAndExactWireByteLayout() {
        val origin = HidEvent.MouseMoveAbs(xNorm = 0, yNorm = 0)
        assertArrayEquals(byteArrayOf(6, 0, 0x00, 0x00, 0x00, 0x00, 0, 0), origin.toBytes())
        assertEquals(origin, HidEvent.decode(origin.toBytes()))

        val center = HidEvent.MouseMoveAbs(xNorm = 32_767, yNorm = 32_767)
        assertArrayEquals(
            byteArrayOf(6, 0, 0xFF.toByte(), 0x7F, 0xFF.toByte(), 0x7F, 0, 0),
            center.toBytes()
        )
        assertEquals(center, HidEvent.decode(center.toBytes()))

        val maxCorner = HidEvent.MouseMoveAbs(xNorm = 65_535, yNorm = 65_535)
        assertArrayEquals(
            byteArrayOf(6, 0, 0xFF.toByte(), 0xFF.toByte(), 0xFF.toByte(), 0xFF.toByte(), 0, 0),
            maxCorner.toBytes()
        )
        assertEquals(maxCorner, HidEvent.decode(maxCorner.toBytes()))

        val asym = HidEvent.MouseMoveAbs(xNorm = 0x1234, yNorm = 0xABCD)
        assertArrayEquals(
            byteArrayOf(6, 0, 0x34, 0x12, 0xCD.toByte(), 0xAB.toByte(), 0, 0),
            asym.toBytes()
        )
        assertEquals(asym, HidEvent.decode(asym.toBytes()))

        // 7. TouchContact (all 4 phases)
        for ((phaseByte, phase) in listOf(
            1 to TouchPhase.DOWN,
            2 to TouchPhase.MOVE,
            3 to TouchPhase.UP,
            4 to TouchPhase.CANCEL
        )) {
            val touch = HidEvent.TouchContact(
                contactId = 2,
                phase = phase,
                xNorm = 0x1234,
                yNorm = 0xABCD
            )
            assertArrayEquals(
                byteArrayOf(7, 2, phaseByte.toByte(), 0, 0x34, 0x12, 0xCD.toByte(), 0xAB.toByte()),
                touch.toBytes()
            )
            assertEquals(touch, HidEvent.decode(touch.toBytes()))
        }

        // Out-of-range coordinates clamp cleanly to unsigned 16-bit 0..65535
        val clamped = HidEvent.MouseMoveAbs(xNorm = -250, yNorm = 99_999)
        assertEquals(HidEvent.MouseMoveAbs(xNorm = 0, yNorm = 65_535), HidEvent.decode(clamped.toBytes()))

        // Non-zero offset encodeInto + decode slice
        val scratch = ByteArray(24)
        asym.encodeInto(scratch, 8)
        assertEquals(asym, HidEvent.decode(scratch, offset = 8, length = NectAdaProto.HID_PACKET_LEN))
    }

    @Test
    fun displayControlMessagesJsonMatchesRustSerdeSchema() {
        val cfg = ControlMessage.ConfigureDisplay(
            enabled = true,
            width = 1920,
            height = 1080,
            fps = 60,
            codec = VideoCodec.H264,
            bitrateBps = 20_000_000
        )
        val cfgFramed = NectAdaProto.encodeControlFrame(cfg)
        val cfgJson = cfgFramed.copyOfRange(4, cfgFramed.size).decodeToString()
        assertTrue(cfgJson.contains("\"type\":\"configure_display\""))
        assertTrue(cfgJson.contains("\"enabled\":true"))
        assertTrue(cfgJson.contains("\"width\":1920"))
        assertTrue(cfgJson.contains("\"height\":1080"))
        assertTrue(cfgJson.contains("\"fps\":60"))
        assertTrue(cfgJson.contains("\"codec\":\"h264\""))
        assertTrue(cfgJson.contains("\"bitrate_bps\":20000000"))
        assertEquals(cfg, NectAdaProto.readControlFrame(ByteArrayInputStream(cfgFramed)))

        val cfgHevc = cfg.copy(enabled = false, codec = VideoCodec.HEVC, bitrateBps = 12_000_000)
        val cfgHevcFramed = NectAdaProto.encodeControlFrame(cfgHevc)
        val cfgHevcJson = cfgHevcFramed.copyOfRange(4, cfgHevcFramed.size).decodeToString()
        assertTrue(cfgHevcJson.contains("\"codec\":\"hevc\""))
        assertTrue(cfgHevcJson.contains("\"enabled\":false"))
        assertEquals(cfgHevc, NectAdaProto.readControlFrame(ByteArrayInputStream(cfgHevcFramed)))

        val keyFramed = NectAdaProto.encodeControlFrame(ControlMessage.RequestDisplayKeyframe)
        val keyJson = keyFramed.copyOfRange(4, keyFramed.size).decodeToString()
        assertEquals("""{"type":"request_display_keyframe"}""", keyJson)
        assertEquals(
            ControlMessage.RequestDisplayKeyframe,
            NectAdaProto.readControlFrame(ByteArrayInputStream(keyFramed))
        )

        val setActive = ControlMessage.SetDisplayActive(enabled = true)
        val activeFramed = NectAdaProto.encodeControlFrame(setActive)
        val activeJson = activeFramed.copyOfRange(4, activeFramed.size).decodeToString()
        assertEquals("""{"type":"set_display_active","enabled":true}""", activeJson)
        assertEquals(setActive, NectAdaProto.readControlFrame(ByteArrayInputStream(activeFramed)))

        val setInactive = ControlMessage.SetDisplayActive(enabled = false)
        val inactiveFramed = NectAdaProto.encodeControlFrame(setInactive)
        val inactiveJson = inactiveFramed.copyOfRange(4, inactiveFramed.size).decodeToString()
        assertEquals("""{"type":"set_display_active","enabled":false}""", inactiveJson)
        assertEquals(setInactive, NectAdaProto.readControlFrame(ByteArrayInputStream(inactiveFramed)))
    }
}
