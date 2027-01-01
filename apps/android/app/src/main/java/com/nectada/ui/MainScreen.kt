package com.nectada.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.nectada.service.LinkStatus
import com.nectada.service.LinkUiState
import com.nectada.service.PermissionSnapshot

@Composable
fun MainScreen(
    state: LinkUiState,
    permissions: PermissionSnapshot,
    onToggleService: () -> Unit,
    onRotatePin: () -> Unit,
    onUnpairAll: () -> Unit,
    onEnterBlackout: () -> Unit,
    onOpenUsbTethering: () -> Unit,
    onRequestMicPermission: () -> Unit,
    onRequestCameraPermission: () -> Unit,
    onRequestNotificationPermission: () -> Unit
) {
    val view = LocalView.current

    val headerStatusText = when (state.status) {
        LinkStatus.USB_TETHER_LINK -> "LINKED"
        LinkStatus.LISTENING -> "WAITING"
        LinkStatus.ERROR -> "ERROR"
        LinkStatus.IDLE -> "IDLE"
    }
    val headerStatusFg = when (state.status) {
        LinkStatus.USB_TETHER_LINK -> NectAdaColors.EmeraldDeep
        LinkStatus.LISTENING -> NectAdaColors.YellowInk
        LinkStatus.ERROR -> NectAdaColors.YellowInk
        LinkStatus.IDLE -> NectAdaColors.InkSecondary
    }
    val headerStatusBg = when (state.status) {
        LinkStatus.USB_TETHER_LINK -> NectAdaColors.EmeraldTint
        LinkStatus.LISTENING -> NectAdaColors.YellowTint
        LinkStatus.ERROR -> NectAdaColors.YellowTint
        LinkStatus.IDLE -> NectAdaColors.SurfaceSubtle
    }
    val headerStatusBorder = when (state.status) {
        LinkStatus.USB_TETHER_LINK -> NectAdaColors.EmeraldBorder
        LinkStatus.LISTENING -> NectAdaColors.YellowBorder
        LinkStatus.ERROR -> NectAdaColors.YellowBorder
        LinkStatus.IDLE -> NectAdaColors.BorderHairline
    }

    Box(modifier = Modifier.fillMaxSize()) {
        DraftingGridBackdrop()

        Column(modifier = Modifier.fillMaxSize()) {
            // Sticky Top Header with Bayer dither accent
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(NectAdaColors.SurfaceWhite)
                    .bayerDither(
                        dotColor = NectAdaColors.InkMuted,
                        alpha = 0.14f,
                        pixelSizeDp = 2.dp,
                        fade = DitherFade.RIGHT_TO_LEFT
                    )
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .statusBarsPadding()
                        .padding(horizontal = 18.dp, vertical = 14.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Row(
                        verticalAlignment = Alignment.Bottom,
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        Text(
                            text = "NECTADA",
                            fontFamily = FontFamily.SansSerif,
                            fontWeight = FontWeight.Black,
                            fontSize = 23.sp,
                            letterSpacing = 2.2.sp,
                            color = NectAdaColors.InkPrimary
                        )
                        Text(
                            text = "v${state.appVersion}",
                            modifier = Modifier.padding(bottom = 3.dp),
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.Medium,
                            fontSize = 10.sp,
                            letterSpacing = 0.6.sp,
                            color = NectAdaColors.InkMuted
                        )
                    }

                    // Double-diamond live status pill
                    Row(
                        modifier = Modifier
                            .background(headerStatusBg)
                            .border(1.dp, headerStatusBorder)
                            .padding(horizontal = 10.dp, vertical = 6.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        NectAdaLinkIcon(
                            pcActive = state.isLinked,
                            phoneActive = true,
                            linked = state.isLinked,
                            width = 38.dp,
                            height = 24.dp
                        )
                        Text(
                            text = headerStatusText,
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.ExtraBold,
                            fontSize = 11.sp,
                            letterSpacing = 0.9.sp,
                            color = headerStatusFg
                        )
                    }
                }
                HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)
            }

            // Scrollable Card Stack (generous horizontal margin showcases HYDE overflowing corners)
            Column(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp, vertical = 20.dp),
                verticalArrangement = Arrangement.spacedBy(20.dp)
            ) {
                if (state.versionMismatch && state.peerAppVersion != null) {
                    DraftingFrame(
                        modifier = Modifier.fillMaxWidth(),
                        cropMarkColor = NectAdaColors.YellowWarn
                    ) {
                        Column(modifier = Modifier.fillMaxWidth()) {
                            SectionHeaderBand(
                                title = "UPDATE NEEDED",
                                badgeText = "v${state.appVersion} ↔ v${state.peerAppVersion}",
                                accentColor = NectAdaColors.YellowWarn,
                                headerBackground = NectAdaColors.YellowTint,
                                badgeFg = NectAdaColors.YellowInk,
                                badgeBg = NectAdaColors.SurfaceWhite,
                                badgeBorder = NectAdaColors.YellowBorder
                            )
                            HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)
                            Text(
                                text = "Update both the PC and Android apps to keep every feature compatible.",
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 16.dp, vertical = 12.dp),
                                fontFamily = FontFamily.SansSerif,
                                fontSize = 13.sp,
                                lineHeight = 18.sp,
                                color = NectAdaColors.InkSecondary
                            )
                        }
                    }
                }

                // 1. USB CONNECTION Card
                val tetherOn = state.usbTetherIp != null
                val connectionBadgeText = when {
                    state.isLinked -> "CONNECTED"
                    state.status == LinkStatus.ERROR -> "CHECK USB"
                    tetherOn -> "READY"
                    else -> "STANDBY"
                }
                val connectionAccent = when {
                    state.isLinked -> NectAdaColors.EmeraldLive
                    state.status == LinkStatus.ERROR -> NectAdaColors.YellowWarn
                    tetherOn -> NectAdaColors.EmeraldLive
                    else -> NectAdaColors.BorderOverflow
                }
                DraftingFrame(
                    modifier = Modifier.fillMaxWidth(),
                    cropMarkColor = connectionAccent
                ) {
                    Column(modifier = Modifier.fillMaxWidth()) {
                        SectionHeaderBand(
                            title = "USB CONNECTION",
                            badgeText = connectionBadgeText,
                            accentColor = when {
                                state.isLinked || tetherOn -> NectAdaColors.EmeraldLive
                                state.status == LinkStatus.ERROR -> NectAdaColors.YellowWarn
                                else -> NectAdaColors.InkPrimary
                            },
                            badgeFg = when {
                                state.isLinked || tetherOn -> NectAdaColors.EmeraldDeep
                                state.status == LinkStatus.ERROR -> NectAdaColors.YellowInk
                                else -> NectAdaColors.InkMuted
                            },
                            badgeBg = when {
                                state.isLinked || tetherOn -> NectAdaColors.EmeraldTint
                                state.status == LinkStatus.ERROR -> NectAdaColors.YellowTint
                                else -> NectAdaColors.SurfaceWhite
                            },
                            badgeBorder = when {
                                state.isLinked || tetherOn -> NectAdaColors.EmeraldBorder
                                state.status == LinkStatus.ERROR -> NectAdaColors.YellowBorder
                                else -> NectAdaColors.BorderHairline
                            }
                        )
                        HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)

                        Column(
                            modifier = Modifier.padding(16.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            val primaryHeadline = when {
                                state.isLinked -> "Connected to ${state.hostName?.takeIf { it.isNotBlank() } ?: "PC"}"
                                state.status == LinkStatus.ERROR -> "Connection paused"
                                tetherOn && state.serviceRunning -> "USB Tethering Active"
                                tetherOn -> "USB Tethering Ready"
                                else -> "Enable USB Tethering to connect"
                            }
                            val secondaryHint = when {
                                state.isLinked -> "Encrypted USB bridge is active."
                                state.status == LinkStatus.ERROR ->
                                    state.statusDetail.ifBlank { "Check your USB cable and restart the service." }
                                tetherOn && state.serviceRunning -> "Open NectAda on your PC to link automatically."
                                tetherOn -> "Tap Start Service below so your PC can connect."
                                else -> "Plug in your USB cable, then turn on USB Tethering below."
                            }

                            Text(
                                text = primaryHeadline,
                                fontFamily = FontFamily.SansSerif,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 14.sp,
                                color = NectAdaColors.InkPrimary,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            Text(
                                text = secondaryHint,
                                fontFamily = FontFamily.SansSerif,
                                fontSize = 12.sp,
                                lineHeight = 17.sp,
                                color = NectAdaColors.InkSecondary,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis
                            )

                            Spacer(modifier = Modifier.height(6.dp))

                            // Architectural TURN ON USB TETHERING CTA with Bayer Dither
                            val tetherInteraction = remember { MutableInteractionSource() }
                            val tetherPressed by tetherInteraction.collectIsPressedAsState()
                            val tetherScale by animateFloatAsState(
                                targetValue = if (tetherPressed) 0.975f else 1f,
                                animationSpec = tween(durationMillis = 60),
                                label = "tetherBtnScale"
                            )
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(48.dp)
                                    .graphicsLayer {
                                        scaleX = tetherScale
                                        scaleY = tetherScale
                                    }
                                    .background(
                                        when {
                                            tetherPressed -> NectAdaColors.SurfaceSubtle
                                            tetherOn -> NectAdaColors.EmeraldTint
                                            else -> NectAdaColors.SurfaceWhite
                                        }
                                    )
                                    .bayerDither(
                                        dotColor = if (tetherOn) NectAdaColors.EmeraldLive else NectAdaColors.InkMuted,
                                        alpha = if (tetherOn) 0.18f else 0.16f,
                                        pixelSizeDp = 2.dp,
                                        fade = DitherFade.RIGHT_TO_LEFT
                                    )
                                    .border(
                                        1.dp,
                                        if (tetherOn) NectAdaColors.EmeraldBorder else NectAdaColors.InkPrimary
                                    )
                                    .clickable(
                                        interactionSource = tetherInteraction,
                                        indication = null,
                                        onClick = {
                                            view.performNectAdaTapHaptic()
                                            onOpenUsbTethering()
                                        }
                                    )
                                    .padding(horizontal = 14.dp),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Text(
                                    text = "TURN ON USB TETHERING",
                                    fontFamily = FontFamily.Monospace,
                                    fontWeight = FontWeight.ExtraBold,
                                    fontSize = 11.sp,
                                    letterSpacing = 0.9.sp,
                                    color = NectAdaColors.InkPrimary
                                )
                                Text(
                                    text = if (tetherOn) "ON ↗" else "OPEN ↗",
                                    fontFamily = FontFamily.Monospace,
                                    fontWeight = FontWeight.ExtraBold,
                                    fontSize = 11.sp,
                                    letterSpacing = 0.8.sp,
                                    color = if (tetherOn) NectAdaColors.EmeraldDeep else NectAdaColors.InkSecondary
                                )
                            }
                        }
                    }
                }

                // 2. PAIRING Card
                DraftingFrame(
                    modifier = Modifier.fillMaxWidth(),
                    cropMarkColor = if (state.encrypted) NectAdaColors.EmeraldLive else NectAdaColors.BorderOverflow
                ) {
                    Column(modifier = Modifier.fillMaxWidth()) {
                        SectionHeaderBand(
                            title = "PAIRING",
                            badgeText = "${state.trustedPcCount} PAIRED",
                            accentColor = if (state.encrypted) NectAdaColors.EmeraldLive else NectAdaColors.InkPrimary,
                            badgeFg = if (state.trustedPcCount > 0) NectAdaColors.EmeraldDeep else NectAdaColors.InkMuted,
                            badgeBg = if (state.trustedPcCount > 0) NectAdaColors.EmeraldTint else NectAdaColors.SurfaceWhite,
                            badgeBorder = if (state.trustedPcCount > 0) NectAdaColors.EmeraldBorder else NectAdaColors.BorderHairline
                        )
                        HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)

                        val formattedPin = if (state.pairingPin.length == 6) {
                            "${state.pairingPin.substring(0, 3)} ${state.pairingPin.substring(3, 6)}"
                        } else {
                            state.pairingPin
                        }

                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 16.dp, vertical = 14.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column(
                                modifier = Modifier.weight(1f),
                                verticalArrangement = Arrangement.spacedBy(4.dp)
                            ) {
                                Text(
                                    text = "PAIRING PIN",
                                    fontFamily = FontFamily.Monospace,
                                    fontWeight = FontWeight.Medium,
                                    fontSize = 10.sp,
                                    letterSpacing = 0.9.sp,
                                    color = NectAdaColors.InkMuted
                                )
                                if (state.serviceRunning) {
                                    Text(
                                        text = formattedPin,
                                        fontFamily = FontFamily.Monospace,
                                        fontWeight = FontWeight.Black,
                                        fontSize = 22.sp,
                                        letterSpacing = 2.4.sp,
                                        color = NectAdaColors.InkPrimary
                                    )
                                } else {
                                    Text(
                                        text = "Start service to view PIN",
                                        fontFamily = FontFamily.SansSerif,
                                        fontWeight = FontWeight.Medium,
                                        fontSize = 13.sp,
                                        color = NectAdaColors.InkSecondary
                                    )
                                }
                            }

                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                if (state.serviceRunning) {
                                    CompactActionButton(
                                        label = "NEW PIN",
                                        fg = NectAdaColors.InkPrimary,
                                        bg = NectAdaColors.SurfaceWhite,
                                        pressedBg = NectAdaColors.SurfaceSubtle,
                                        border = NectAdaColors.InkPrimary,
                                        onClick = {
                                            view.performNectAdaConfirmHaptic()
                                            onRotatePin()
                                        }
                                    )
                                }
                                if (state.trustedPcCount > 0) {
                                    CompactActionButton(
                                        label = "UNPAIR",
                                        fg = NectAdaColors.YellowInk,
                                        bg = NectAdaColors.YellowTint,
                                        pressedBg = NectAdaColors.YellowBorder.copy(alpha = 0.35f),
                                        border = NectAdaColors.YellowBorder,
                                        onClick = {
                                            view.performNectAdaConfirmHaptic()
                                            onUnpairAll()
                                        }
                                    )
                                }
                            }
                        }
                    }
                }

                // 3. ACTIVE STREAMS Card
                val activeStreamCount =
                    (if (state.speakerEnabled) 1 else 0) +
                        (if (state.micEnabled) 1 else 0) +
                        (if (state.cameraEnabled) 1 else 0)

                DraftingFrame(
                    modifier = Modifier.fillMaxWidth(),
                    cropMarkColor = if (activeStreamCount > 0) NectAdaColors.EmeraldLive else NectAdaColors.BorderOverflow
                ) {
                    Column(modifier = Modifier.fillMaxWidth()) {
                        SectionHeaderBand(
                            title = "ACTIVE STREAMS",
                            badgeText = if (activeStreamCount > 0) "$activeStreamCount LIVE" else "ALL OFF",
                            accentColor = if (activeStreamCount > 0) NectAdaColors.EmeraldLive else NectAdaColors.InkPrimary,
                            badgeFg = if (activeStreamCount > 0) NectAdaColors.EmeraldDeep else NectAdaColors.InkMuted,
                            badgeBg = if (activeStreamCount > 0) NectAdaColors.EmeraldTint else NectAdaColors.SurfaceWhite,
                            badgeBorder = if (activeStreamCount > 0) NectAdaColors.EmeraldBorder else NectAdaColors.BorderHairline
                        )
                        HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)

                        Row(modifier = Modifier.fillMaxWidth()) {
                            StreamTile(
                                title = "SPEAKER",
                                statusText = if (state.speakerEnabled) "ACTIVE" else "OFF",
                                active = state.speakerEnabled,
                                warning = false,
                                modifier = Modifier.weight(1f)
                            )
                            Box(
                                modifier = Modifier
                                    .width(1.dp)
                                    .height(68.dp)
                                    .background(NectAdaColors.BorderHairline)
                            )
                            StreamTile(
                                title = "MIC",
                                statusText = when {
                                    state.micEnabled -> "ACTIVE"
                                    !permissions.micGranted -> "NEED PERM"
                                    else -> "OFF"
                                },
                                active = state.micEnabled,
                                warning = !permissions.micGranted,
                                modifier = Modifier.weight(1f)
                            )
                            Box(
                                modifier = Modifier
                                    .width(1.dp)
                                    .height(68.dp)
                                    .background(NectAdaColors.BorderHairline)
                            )
                            StreamTile(
                                title = "CAMERA",
                                statusText = when {
                                    state.cameraEnabled -> "ACTIVE"
                                    !permissions.cameraGranted -> "NEED PERM"
                                    else -> "OFF"
                                },
                                active = state.cameraEnabled,
                                warning = !permissions.cameraGranted,
                                modifier = Modifier.weight(1f)
                            )
                        }
                    }
                }

                // 4. PERMISSIONS Card (only shown when missing)
                val missingAny = !permissions.micGranted ||
                    !permissions.cameraGranted ||
                    (permissions.notificationsRequired && !permissions.notificationsGranted)
                if (missingAny) {
                    DraftingFrame(
                        modifier = Modifier.fillMaxWidth(),
                        cropMarkColor = NectAdaColors.YellowWarn
                    ) {
                        Column(modifier = Modifier.fillMaxWidth()) {
                            SectionHeaderBand(
                                title = "PERMISSIONS",
                                badgeText = "REQUIRED",
                                accentColor = NectAdaColors.YellowWarn,
                                headerBackground = NectAdaColors.YellowTint,
                                badgeFg = NectAdaColors.YellowInk,
                                badgeBg = NectAdaColors.SurfaceWhite,
                                badgeBorder = NectAdaColors.YellowBorder
                            )
                            HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)

                            if (!permissions.micGranted) {
                                PermissionRow(
                                    label = "MICROPHONE",
                                    detail = "Use your phone microphone on PC",
                                    onGrant = onRequestMicPermission
                                )
                            }
                            if (!permissions.cameraGranted) {
                                if (!permissions.micGranted) {
                                    HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)
                                }
                                PermissionRow(
                                    label = "CAMERA",
                                    detail = "Use your phone camera on PC",
                                    onGrant = onRequestCameraPermission
                                )
                            }
                            if (permissions.notificationsRequired && !permissions.notificationsGranted) {
                                if (!permissions.micGranted || !permissions.cameraGranted) {
                                    HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)
                                }
                                PermissionRow(
                                    label = "NOTIFICATIONS",
                                    detail = "Keep connection active in background",
                                    onGrant = onRequestNotificationPermission
                                )
                            }
                        }
                    }
                }
            }

            // Sticky Bottom Action Bar (symmetrical 50/50 Start/Stop & OLED Dock + Bayer dither)
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(NectAdaColors.SurfaceWhite)
                    .bayerDither(
                        dotColor = NectAdaColors.InkMuted,
                        alpha = 0.14f,
                        pixelSizeDp = 2.dp,
                        fade = DitherFade.BOTTOM_TO_TOP
                    )
            ) {
                HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .navigationBarsPadding()
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    val isRunning = state.serviceRunning
                    PrimaryActionButton(
                        label = if (isRunning) "STOP SERVICE" else "START SERVICE",
                        backgroundColor = if (isRunning) NectAdaColors.YellowWarn else NectAdaColors.EmeraldLive,
                        pressedBackgroundColor = if (isRunning) Color(0xFFD4A106) else Color(0xFF259E3B),
                        borderColor = if (isRunning) NectAdaColors.YellowInk else NectAdaColors.EmeraldDeep,
                        textColor = if (isRunning) NectAdaColors.InkPrimary else NectAdaColors.SoftOnDark,
                        ditherDotColor = if (isRunning) NectAdaColors.InkPrimary else NectAdaColors.SoftOnDark,
                        ditherAlpha = if (isRunning) 0.14f else 0.18f,
                        modifier = Modifier
                            .weight(1f)
                            .height(54.dp),
                        onClick = {
                            view.performNectAdaConfirmHaptic()
                            onToggleService()
                        }
                    )

                    PrimaryActionButton(
                        label = "OLED DOCK",
                        backgroundColor = NectAdaColors.CharcoalButton,
                        pressedBackgroundColor = Color(0xFF282830),
                        borderColor = NectAdaColors.InkPrimary,
                        textColor = NectAdaColors.SoftOnDark,
                        ditherDotColor = NectAdaColors.SoftOnDark,
                        ditherAlpha = 0.14f,
                        modifier = Modifier
                            .weight(1f)
                            .height(54.dp),
                        onClick = {
                            view.performNectAdaTapHaptic()
                            onEnterBlackout()
                        }
                    )
                }
            }
        }
    }
}

@Composable
private fun SectionHeaderBand(
    title: String,
    badgeText: String,
    accentColor: Color,
    headerBackground: Color = NectAdaColors.SurfaceSubtle,
    badgeFg: Color = NectAdaColors.InkMuted,
    badgeBg: Color = NectAdaColors.SurfaceWhite,
    badgeBorder: Color = NectAdaColors.BorderHairline
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(headerBackground)
            .bayerDither(
                dotColor = NectAdaColors.InkMuted,
                alpha = 0.08f,
                pixelSizeDp = 2.dp,
                fade = DitherFade.RIGHT_TO_LEFT
            )
            .padding(start = 14.dp, end = 14.dp, top = 11.dp, bottom = 11.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            Box(
                modifier = Modifier
                    .width(3.dp)
                    .height(16.dp)
                    .background(accentColor)
            )
            Text(
                text = title,
                fontFamily = FontFamily.SansSerif,
                fontWeight = FontWeight.ExtraBold,
                fontSize = 15.sp,
                letterSpacing = 1.3.sp,
                color = NectAdaColors.InkPrimary
            )
        }

        Text(
            text = badgeText,
            modifier = Modifier
                .background(badgeBg)
                .border(1.dp, badgeBorder)
                .padding(horizontal = 8.dp, vertical = 3.dp),
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Bold,
            fontSize = 10.sp,
            letterSpacing = 0.8.sp,
            color = badgeFg
        )
    }
}

@Composable
private fun PrimaryActionButton(
    label: String,
    backgroundColor: Color,
    pressedBackgroundColor: Color,
    borderColor: Color,
    textColor: Color,
    ditherDotColor: Color,
    ditherAlpha: Float,
    modifier: Modifier = Modifier,
    onClick: () -> Unit
) {
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.97f else 1f,
        animationSpec = tween(durationMillis = 60),
        label = "primaryBtnScale"
    )

    Box(
        modifier = modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .background(if (pressed) pressedBackgroundColor else backgroundColor)
            .bayerDither(
                dotColor = ditherDotColor,
                alpha = ditherAlpha,
                pixelSizeDp = 2.dp,
                fade = DitherFade.BOTTOM_RIGHT
            )
            .border(1.dp, borderColor)
            .clickable(
                interactionSource = interaction,
                indication = null,
                onClick = onClick
            ),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.ExtraBold,
            fontSize = 13.sp,
            letterSpacing = 1.0.sp,
            color = textColor,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
private fun CompactActionButton(
    label: String,
    fg: Color,
    bg: Color,
    pressedBg: Color,
    border: Color,
    onClick: () -> Unit
) {
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.95f else 1f,
        animationSpec = tween(durationMillis = 55),
        label = "compactActionScale"
    )

    Box(
        modifier = Modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .background(if (pressed) pressedBg else bg)
            .border(1.dp, border)
            .clickable(
                interactionSource = interaction,
                indication = null,
                onClick = onClick
            )
            .padding(horizontal = 11.dp, vertical = 8.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.ExtraBold,
            fontSize = 10.sp,
            letterSpacing = 0.8.sp,
            color = fg
        )
    }
}

@Composable
private fun StreamTile(
    title: String,
    statusText: String,
    active: Boolean,
    warning: Boolean,
    modifier: Modifier = Modifier
) {
    val dotColor = when {
        active -> NectAdaColors.EmeraldLive
        warning -> NectAdaColors.YellowWarn
        else -> NectAdaColors.BorderHairline
    }
    val tileBg = when {
        active -> NectAdaColors.EmeraldTint
        warning -> NectAdaColors.YellowTint
        else -> NectAdaColors.SurfaceWhite
    }
    val statusColor = when {
        active -> NectAdaColors.EmeraldDeep
        warning -> NectAdaColors.YellowInk
        else -> NectAdaColors.InkMuted
    }

    Column(
        modifier = modifier
            .height(68.dp)
            .background(tileBg)
            .padding(horizontal = 12.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.SpaceBetween
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(7.dp)
        ) {
            LiveDiamond(color = dotColor, pulse = active, size = 8.dp)
            Text(
                text = title,
                fontFamily = FontFamily.SansSerif,
                fontWeight = FontWeight.Bold,
                fontSize = 12.sp,
                letterSpacing = 0.5.sp,
                color = NectAdaColors.InkPrimary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        }
        Text(
            text = statusText,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Bold,
            fontSize = 10.sp,
            letterSpacing = 0.7.sp,
            color = statusColor,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
private fun PermissionRow(
    label: String,
    detail: String,
    onGrant: () -> Unit
) {
    val view = LocalView.current

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 12.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(
            modifier = Modifier
                .weight(1f)
                .padding(end = 12.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp)
        ) {
            Text(
                text = label,
                fontFamily = FontFamily.SansSerif,
                fontWeight = FontWeight.Bold,
                fontSize = 12.sp,
                letterSpacing = 0.6.sp,
                color = NectAdaColors.InkPrimary
            )
            Text(
                text = detail,
                fontFamily = FontFamily.SansSerif,
                fontSize = 12.sp,
                color = NectAdaColors.InkSecondary
            )
        }

        CompactActionButton(
            label = "ALLOW",
            fg = NectAdaColors.SoftOnDark,
            bg = NectAdaColors.CharcoalButton,
            pressedBg = NectAdaColors.InkSecondary,
            border = NectAdaColors.InkPrimary,
            onClick = {
                view.performNectAdaTapHaptic()
                onGrant()
            }
        )
    }
}
