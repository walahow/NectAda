package com.nectada.ui

import android.os.Build
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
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
import java.util.Locale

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

    val statusColor = when (state.status) {
        LinkStatus.USB_TETHER_LINK -> NectAdaColors.EmeraldLive
        LinkStatus.LISTENING -> NectAdaColors.AmberWarn
        LinkStatus.ERROR -> NectAdaColors.RedAlert
        LinkStatus.IDLE -> NectAdaColors.InkMuted
    }
    val statusBg = when (state.status) {
        LinkStatus.USB_TETHER_LINK -> NectAdaColors.EmeraldTint
        LinkStatus.LISTENING -> NectAdaColors.AmberTint
        LinkStatus.ERROR -> NectAdaColors.RedTint
        LinkStatus.IDLE -> NectAdaColors.SurfaceSubtle
    }

    Box(modifier = Modifier.fillMaxSize()) {
        DraftingGridBackdrop()

        Column(
            modifier = Modifier
                .fillMaxSize()
                .systemBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            // Header bar
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        text = "NECTADA",
                        fontFamily = FontFamily.SansSerif,
                        fontWeight = FontWeight.Black,
                        fontSize = 22.sp,
                        letterSpacing = 2.4.sp,
                        color = NectAdaColors.InkPrimary
                    )
                    Text(
                        text = "v${state.appVersion} · ANDROID API ${Build.VERSION.SDK_INT}",
                        fontFamily = FontFamily.Monospace,
                        fontSize = 10.sp,
                        letterSpacing = 1.0.sp,
                        color = NectAdaColors.InkMuted
                    )
                }

                // Live status badge
                Row(
                    modifier = Modifier
                        .background(statusBg)
                        .border(1.dp, if (state.isLinked) NectAdaColors.EmeraldBorder else NectAdaColors.BorderHairline)
                        .padding(horizontal = 10.dp, vertical = 6.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    LiveDiamond(
                        color = statusColor,
                        pulse = state.isLinked || state.status == LinkStatus.LISTENING
                    )
                    Text(
                        text = when {
                            state.status == LinkStatus.USB_TETHER_LINK && state.usbVideoDedicated -> "USB TETHER · DUAL-PIPE"
                            else -> state.status.label
                        },
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                        fontSize = 11.sp,
                        letterSpacing = 0.8.sp,
                        color = if (state.isLinked) NectAdaColors.InkPrimary else statusColor
                    )
                }
            }

            if (state.versionMismatch && state.peerAppVersion != null) {
                DraftingFrame(
                    modifier = Modifier.fillMaxWidth(),
                    cropMarkColor = NectAdaColors.AmberWarn
                ) {
                    Column(modifier = Modifier.fillMaxWidth()) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .background(NectAdaColors.AmberTint)
                                .padding(horizontal = 14.dp, vertical = 7.dp),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            LiveDiamond(color = NectAdaColors.AmberWarn, pulse = false, size = 7.dp)
                            Text(
                                text = "VERSION MISMATCH · PHONE v${state.appVersion} ↔ PC v${state.peerAppVersion}",
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Bold,
                                fontSize = 10.sp,
                                letterSpacing = 0.6.sp,
                                color = NectAdaColors.InkPrimary
                            )
                        }
                        HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)
                        Text(
                            text = "Update both PC & Android apps for full compatibility.",
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 14.dp, vertical = 9.dp),
                            fontFamily = FontFamily.SansSerif,
                            fontSize = 11.sp,
                            color = NectAdaColors.InkSecondary
                        )
                    }
                }
            }

            // Endpoint & Transport card
            DraftingFrame(
                modifier = Modifier.fillMaxWidth(),
                cropMarkColor = if (state.isLinked) NectAdaColors.EmeraldLive else NectAdaColors.InkPrimary
            ) {
                Column(modifier = Modifier.fillMaxWidth()) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(NectAdaColors.SurfaceSubtle)
                            .padding(horizontal = 14.dp, vertical = 8.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = "ENDPOINT / CONTROL TCP",
                            fontFamily = FontFamily.Monospace,
                            fontSize = 10.sp,
                            letterSpacing = 1.0.sp,
                            color = NectAdaColors.InkSecondary
                        )
                        val endpointBadgeText = when {
                            state.usbVideoDedicated -> "DUAL-PIPE :49203"
                            state.usbTetherIp != null -> "USB TETHER READY"
                            else -> "TETHER STANDBY"
                        }
                        val endpointBadgeLive = state.usbVideoDedicated || state.usbTetherIp != null
                        Text(
                            text = endpointBadgeText,
                            fontFamily = FontFamily.Monospace,
                            fontSize = 10.sp,
                            letterSpacing = 0.8.sp,
                            color = if (endpointBadgeLive) {
                                NectAdaColors.EmeraldLive
                            } else {
                                NectAdaColors.InkMuted
                            }
                        )
                    }
                    HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)

                    Column(
                        modifier = Modifier.padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        val showUsbTetherEndpoint = state.usbTetherIp != null
                        Text(
                            text = if (showUsbTetherEndpoint) {
                                "${state.usbTetherIp}:${state.controlPort} (USB TETHER)"
                            } else {
                                "AWAITING USB TETHER"
                            },
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.Bold,
                            fontSize = if (showUsbTetherEndpoint) 15.sp else 18.sp,
                            letterSpacing = 0.4.sp,
                            color = NectAdaColors.InkPrimary
                        )
                        Text(
                            text = state.statusDetail,
                            fontFamily = FontFamily.Monospace,
                            fontSize = 11.sp,
                            color = NectAdaColors.InkSecondary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        Spacer(modifier = Modifier.height(4.dp))
                        val tetherOn = state.usbTetherIp != null
                        val tetherInteraction = remember { MutableInteractionSource() }
                        val tetherPressed by tetherInteraction.collectIsPressedAsState()
                        val tetherScale by animateFloatAsState(
                            targetValue = if (tetherPressed) 0.97f else 1f,
                            animationSpec = tween(durationMillis = 60),
                            label = "tetherBtnScale"
                        )
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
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
                                .padding(horizontal = 12.dp, vertical = 9.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Text(
                                text = "USB TETHERING SETTINGS",
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Bold,
                                fontSize = 10.sp,
                                letterSpacing = 0.9.sp,
                                color = NectAdaColors.InkPrimary
                            )
                            Text(
                                text = if (tetherOn) "ON · OPEN ↗" else "OPEN ↗",
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Bold,
                                fontSize = 10.sp,
                                letterSpacing = 0.8.sp,
                                color = if (tetherOn) NectAdaColors.EmeraldLive else NectAdaColors.InkSecondary
                            )
                        }
                        Spacer(modifier = Modifier.height(2.dp))
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            MetaPair("HOST", state.hostName ?: "AWAITING PC")
                            MetaPair("CRYPTO", if (state.encrypted) "AES-256-GCM" else "STANDBY")
                            MetaPair("ENGINE", state.speakerModeLabel)
                        }
                    }
                }
            }

            // Security & Pairing card (Transport Mode + 6-digit Pairing PIN + Trusted PCs)
            DraftingFrame(
                modifier = Modifier.fillMaxWidth(),
                cropMarkColor = if (state.encrypted) NectAdaColors.EmeraldLive else NectAdaColors.InkPrimary
            ) {
                Column(modifier = Modifier.fillMaxWidth()) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(NectAdaColors.SurfaceSubtle)
                            .padding(horizontal = 14.dp, vertical = 8.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = "SECURITY // E2E PAIRING",
                            fontFamily = FontFamily.Monospace,
                            fontSize = 10.sp,
                            letterSpacing = 1.0.sp,
                            color = NectAdaColors.InkSecondary
                        )
                        Text(
                            text = "TRUSTED PCS: ${state.trustedPcCount}",
                            fontFamily = FontFamily.Monospace,
                            fontSize = 10.sp,
                            letterSpacing = 0.8.sp,
                            color = NectAdaColors.InkPrimary
                        )
                    }
                    HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)

                    // 6-Digit Pairing PIN & Revoke Controls
                    val formattedPin = if (state.pairingPin.length == 6) {
                        "${state.pairingPin.substring(0, 3)} ${state.pairingPin.substring(3, 6)}"
                    } else {
                        state.pairingPin
                    }
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 14.dp, vertical = 10.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(
                                text = "FIRST-TIME PAIRING PIN",
                                fontFamily = FontFamily.Monospace,
                                fontSize = 9.sp,
                                letterSpacing = 0.8.sp,
                                color = NectAdaColors.InkMuted
                            )
                            Text(
                                text = if (state.serviceRunning) formattedPin else "START SERVICE",
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Black,
                                fontSize = if (state.serviceRunning) 20.sp else 12.sp,
                                letterSpacing = 2.0.sp,
                                color = NectAdaColors.InkPrimary
                            )
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            if (state.serviceRunning) {
                                val pinInteraction = remember { MutableInteractionSource() }
                                val pinPressed by pinInteraction.collectIsPressedAsState()
                                val pinScale by animateFloatAsState(
                                    targetValue = if (pinPressed) 0.94f else 1f,
                                    animationSpec = tween(durationMillis = 55),
                                    label = "newPinScale"
                                )
                                Box(
                                    modifier = Modifier
                                        .graphicsLayer {
                                            scaleX = pinScale
                                            scaleY = pinScale
                                        }
                                        .background(if (pinPressed) NectAdaColors.SurfaceSubtle else NectAdaColors.SurfaceWhite)
                                        .border(1.dp, NectAdaColors.InkPrimary)
                                        .clickable(
                                            interactionSource = pinInteraction,
                                            indication = null,
                                            onClick = {
                                                view.performNectAdaConfirmHaptic()
                                                onRotatePin()
                                            }
                                        )
                                        .padding(horizontal = 10.dp, vertical = 6.dp)
                                ) {
                                    Text(
                                        text = "NEW PIN",
                                        fontFamily = FontFamily.Monospace,
                                        fontWeight = FontWeight.Bold,
                                        fontSize = 10.sp,
                                        color = NectAdaColors.InkPrimary
                                    )
                                }
                            }
                            if (state.trustedPcCount > 0) {
                                val unpairInteraction = remember { MutableInteractionSource() }
                                val unpairPressed by unpairInteraction.collectIsPressedAsState()
                                val unpairScale by animateFloatAsState(
                                    targetValue = if (unpairPressed) 0.94f else 1f,
                                    animationSpec = tween(durationMillis = 55),
                                    label = "unpairScale"
                                )
                                Box(
                                    modifier = Modifier
                                        .graphicsLayer {
                                            scaleX = unpairScale
                                            scaleY = unpairScale
                                        }
                                        .background(if (unpairPressed) NectAdaColors.RedTint else NectAdaColors.SurfaceWhite)
                                        .border(1.dp, NectAdaColors.RedAlert)
                                        .clickable(
                                            interactionSource = unpairInteraction,
                                            indication = null,
                                            onClick = {
                                                view.performNectAdaConfirmHaptic()
                                                onUnpairAll()
                                            }
                                        )
                                        .padding(horizontal = 10.dp, vertical = 6.dp)
                                ) {
                                    Text(
                                        text = "UNPAIR",
                                        fontFamily = FontFamily.Monospace,
                                        fontWeight = FontWeight.Bold,
                                        fontSize = 10.sp,
                                        color = NectAdaColors.RedAlert
                                    )
                                }
                            }
                        }
                    }
                }
            }

            // Active streams strip
            DraftingFrame(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.fillMaxWidth()) {
                    Text(
                        text = "ACTIVE STREAMS",
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(NectAdaColors.SurfaceSubtle)
                            .padding(horizontal = 14.dp, vertical = 8.dp),
                        fontFamily = FontFamily.Monospace,
                        fontSize = 10.sp,
                        letterSpacing = 1.0.sp,
                        color = NectAdaColors.InkSecondary
                    )
                    HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)

                    Row(modifier = Modifier.fillMaxWidth()) {
                        StreamTile(
                            title = "SPEAKER",
                            subtitle = "48K PCM",
                            active = state.speakerEnabled,
                            modifier = Modifier.weight(1f)
                        )
                        Box(
                            modifier = Modifier
                                .width(1.dp)
                                .height(64.dp)
                                .background(NectAdaColors.BorderHairline)
                        )
                        StreamTile(
                            title = "MIC",
                            subtitle = if (permissions.micGranted) "RAW IN" else "NO PERM",
                            active = state.micEnabled,
                            warning = !permissions.micGranted,
                            modifier = Modifier.weight(1f)
                        )
                        Box(
                            modifier = Modifier
                                .width(1.dp)
                                .height(64.dp)
                                .background(NectAdaColors.BorderHairline)
                        )
                        StreamTile(
                            title = "CAM",
                            subtitle = if (permissions.cameraGranted) state.cameraLabel else "NO PERM",
                            active = state.cameraEnabled,
                            warning = !permissions.cameraGranted,
                            modifier = Modifier.weight(1.2f)
                        )
                    }
                }
            }

            // Telemetry 2x2 HUD
            DraftingFrame(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.fillMaxWidth()) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(NectAdaColors.SurfaceSubtle)
                            .padding(horizontal = 14.dp, vertical = 8.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = "TELEMETRY · 500 MS",
                            fontFamily = FontFamily.Monospace,
                            fontSize = 10.sp,
                            letterSpacing = 1.0.sp,
                            color = NectAdaColors.InkSecondary
                        )
                        if (state.thermalStatusLabel == "WARM" || state.thermalStatusLabel == "THROTTLE") {
                            val isThrottle = state.thermalStatusLabel == "THROTTLE"
                            val badgeColor = if (isThrottle) NectAdaColors.RedAlert else NectAdaColors.AmberWarn
                            val badgeBg = if (isThrottle) NectAdaColors.RedTint else NectAdaColors.AmberTint
                            Text(
                                text = "THERMAL · ${state.thermalStatusLabel}",
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Bold,
                                fontSize = 9.sp,
                                letterSpacing = 0.8.sp,
                                color = badgeColor,
                                modifier = Modifier
                                    .background(badgeBg)
                                    .border(1.dp, badgeColor)
                                    .padding(horizontal = 6.dp, vertical = 2.dp)
                            )
                        }
                    }
                    HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)

                    Row(modifier = Modifier.fillMaxWidth()) {
                        TelemetryCell(
                            label = "BUFFER FILL",
                            value = String.format(Locale.US, "%.1f ms", state.bufferFillMs),
                            sub = String.format(Locale.US, "TARGET %.0f ms", state.targetBufferMs),
                            modifier = Modifier.weight(1f)
                        )
                        Box(
                            modifier = Modifier
                                .width(1.dp)
                                .height(74.dp)
                                .background(NectAdaColors.BorderHairline)
                        )
                        TelemetryCell(
                            label = "UNDERRUNS",
                            value = state.underruns.toString(),
                            sub = "OVERRUNS ${state.overruns}",
                            valueColor = if (state.underruns > 0L) NectAdaColors.AmberWarn else NectAdaColors.InkPrimary,
                            modifier = Modifier.weight(1f)
                        )
                    }
                    HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)
                    Row(modifier = Modifier.fillMaxWidth()) {
                        TelemetryCell(
                            label = "BATTERY",
                            value = "${state.batteryPct}%",
                            sub = when {
                                state.batteryPct < 20 -> "LOW CHARGE"
                                !state.batteryOptIgnored -> "OPT RESTRICTED"
                                else -> "NOMINAL"
                            },
                            valueColor = if (state.batteryPct < 20) NectAdaColors.RedAlert else NectAdaColors.InkPrimary,
                            modifier = Modifier.weight(1f)
                        )
                        Box(
                            modifier = Modifier
                                .width(1.dp)
                                .height(74.dp)
                                .background(NectAdaColors.BorderHairline)
                        )
                        val isThrottle = state.thermalStatusLabel == "THROTTLE"
                        val isWarm = state.thermalStatusLabel == "WARM" || state.tempC >= 42f
                        TelemetryCell(
                            label = "TEMP",
                            value = String.format(Locale.US, "%.1f °C", state.tempC),
                            sub = when {
                                isThrottle -> "THROTTLE · 6M CAP"
                                isWarm -> "WARM · 12M CAP"
                                else -> state.thermalStatusLabel
                            },
                            valueColor = when {
                                isThrottle -> NectAdaColors.RedAlert
                                isWarm -> NectAdaColors.AmberWarn
                                else -> NectAdaColors.InkPrimary
                            },
                            modifier = Modifier.weight(1f)
                        )
                    }
                    if (state.bypassChargingHint) {
                        HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)
                        Text(
                            text = "TIP: ENABLE XOS BYPASS CHARGING TO CUT USB HEAT",
                            modifier = Modifier
                                .fillMaxWidth()
                                .background(NectAdaColors.SurfaceSubtle)
                                .padding(horizontal = 14.dp, vertical = 7.dp),
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 9.sp,
                            letterSpacing = 0.6.sp,
                            color = NectAdaColors.InkSecondary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                }
            }

            // Primary controls
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                Button(
                    onClick = {
                        view.performNectAdaConfirmHaptic()
                        onToggleService()
                    },
                    shape = RectangleShape,
                    colors = ButtonDefaults.buttonColors(
                        containerColor = if (state.serviceRunning) NectAdaColors.RedAlert else NectAdaColors.InkPrimary,
                        contentColor = NectAdaColors.SurfaceWhite
                    ),
                    modifier = Modifier
                        .weight(1.35f)
                        .height(48.dp)
                ) {
                    Text(
                        text = if (state.serviceRunning) "STOP SERVICE" else "START SERVICE",
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                        fontSize = 12.sp,
                        letterSpacing = 1.0.sp
                    )
                }

                OutlinedButton(
                    onClick = {
                        view.performNectAdaTapHaptic()
                        onEnterBlackout()
                    },
                    shape = RectangleShape,
                    border = BorderStroke(1.dp, NectAdaColors.InkPrimary),
                    colors = ButtonDefaults.outlinedButtonColors(
                        containerColor = NectAdaColors.SurfaceWhite,
                        contentColor = NectAdaColors.InkPrimary
                    ),
                    modifier = Modifier
                        .weight(1f)
                        .height(48.dp)
                ) {
                    Text(
                        text = "OLED DOCK",
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                        fontSize = 11.sp,
                        letterSpacing = 0.7.sp
                    )
                }
            }

            // Runtime permission prompts
            val missingAny = !permissions.micGranted ||
                !permissions.cameraGranted ||
                (permissions.notificationsRequired && !permissions.notificationsGranted)
            if (missingAny) {
                DraftingFrame(
                    modifier = Modifier.fillMaxWidth(),
                    cropMarkColor = NectAdaColors.AmberWarn
                ) {
                    Column(modifier = Modifier.fillMaxWidth()) {
                        Text(
                            text = "RUNTIME PERMISSIONS",
                            modifier = Modifier
                                .fillMaxWidth()
                                .background(NectAdaColors.AmberTint)
                                .padding(horizontal = 14.dp, vertical = 7.dp),
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.Bold,
                            fontSize = 10.sp,
                            letterSpacing = 1.0.sp,
                            color = NectAdaColors.InkPrimary
                        )
                        HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)

                        if (!permissions.micGranted) {
                            PermissionRow(
                                label = "MICROPHONE",
                                detail = "48 kHz UNPROCESSED capture",
                                onGrant = onRequestMicPermission
                            )
                        }
                        if (!permissions.cameraGranted) {
                            if (!permissions.micGranted) {
                                HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)
                            }
                            PermissionRow(
                                label = "CAMERA",
                                detail = "1080p30 zero-copy MediaCodec",
                                onGrant = onRequestCameraPermission
                            )
                        }
                        if (permissions.notificationsRequired && !permissions.notificationsGranted) {
                            if (!permissions.micGranted || !permissions.cameraGranted) {
                                HorizontalDivider(color = NectAdaColors.BorderHairline, thickness = 1.dp)
                            }
                            PermissionRow(
                                label = "NOTIFICATIONS",
                                detail = "Android 13+ foreground status",
                                onGrant = onRequestNotificationPermission
                            )
                        }
                    }
                }
            }

            // Capabilities footer
            val keyLl = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) "ON" else "STD"
            val fgs34 = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) "TYPED" else "COMPAT"
            Text(
                text = "KEY-LL:$keyLl · FGS:$fgs34 · USB TETHER :49200 / :49201 / :49203",
                fontFamily = FontFamily.Monospace,
                fontSize = 9.sp,
                letterSpacing = 0.5.sp,
                color = NectAdaColors.InkMuted,
                modifier = Modifier.padding(top = 4.dp)
            )
        }
    }
}

@Composable
private fun MetaPair(label: String, value: String) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(
            text = label,
            fontFamily = FontFamily.Monospace,
            fontSize = 9.sp,
            letterSpacing = 0.8.sp,
            color = NectAdaColors.InkMuted
        )
        Text(
            text = value,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.SemiBold,
            fontSize = 11.sp,
            color = NectAdaColors.InkPrimary,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
private fun StreamTile(
    title: String,
    subtitle: String,
    active: Boolean,
    modifier: Modifier = Modifier,
    warning: Boolean = false
) {
    val dotColor = when {
        active -> NectAdaColors.EmeraldLive
        warning -> NectAdaColors.AmberWarn
        else -> NectAdaColors.BorderHairline
    }
    Column(
        modifier = modifier
            .height(64.dp)
            .padding(horizontal = 10.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.SpaceBetween
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            LiveDiamond(color = dotColor, pulse = active, size = 7.dp)
            Text(
                text = title,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 11.sp,
                letterSpacing = 0.6.sp,
                color = NectAdaColors.InkPrimary
            )
        }
        Text(
            text = subtitle,
            fontFamily = FontFamily.Monospace,
            fontSize = 10.sp,
            color = if (warning) NectAdaColors.AmberWarn else NectAdaColors.InkSecondary,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
private fun TelemetryCell(
    label: String,
    value: String,
    sub: String,
    modifier: Modifier = Modifier,
    valueColor: Color = NectAdaColors.InkPrimary
) {
    Column(
        modifier = modifier
            .height(74.dp)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.SpaceBetween
    ) {
        Text(
            text = label,
            fontFamily = FontFamily.Monospace,
            fontSize = 10.sp,
            letterSpacing = 0.8.sp,
            color = NectAdaColors.InkMuted
        )
        Text(
            text = value,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Bold,
            fontSize = 18.sp,
            color = valueColor
        )
        Text(
            text = sub,
            fontFamily = FontFamily.Monospace,
            fontSize = 9.sp,
            letterSpacing = 0.5.sp,
            color = NectAdaColors.InkSecondary
        )
    }
}

@Composable
private fun PermissionRow(
    label: String,
    detail: String,
    onGrant: () -> Unit
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 14.dp, vertical = 10.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(2.dp), modifier = Modifier.weight(1f)) {
            Text(
                text = label,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 11.sp,
                color = NectAdaColors.InkPrimary
            )
            Text(
                text = detail,
                fontFamily = FontFamily.SansSerif,
                fontSize = 11.sp,
                color = NectAdaColors.InkSecondary
            )
        }
        val grantView = LocalView.current
        val grantInteraction = remember { MutableInteractionSource() }
        val grantPressed by grantInteraction.collectIsPressedAsState()
        val grantScale by animateFloatAsState(
            targetValue = if (grantPressed) 0.94f else 1f,
            animationSpec = tween(durationMillis = 55),
            label = "grantScale"
        )
        Box(
            modifier = Modifier
                .graphicsLayer {
                    scaleX = grantScale
                    scaleY = grantScale
                }
                .background(if (grantPressed) NectAdaColors.InkSecondary else NectAdaColors.InkPrimary)
                .clickable(
                    interactionSource = grantInteraction,
                    indication = null,
                    onClick = {
                        grantView.performNectAdaTapHaptic()
                        onGrant()
                    }
                )
                .padding(horizontal = 12.dp, vertical = 6.dp)
        ) {
            Text(
                text = "GRANT",
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 10.sp,
                letterSpacing = 0.8.sp,
                color = NectAdaColors.SurfaceWhite
            )
        }
    }
}
