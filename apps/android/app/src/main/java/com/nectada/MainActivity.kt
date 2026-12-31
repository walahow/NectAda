package com.nectada

import android.Manifest
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.nectada.net.AndroidTrustStore
import com.nectada.net.NetworkInfo
import com.nectada.service.LinkForegroundService
import com.nectada.service.LinkStateRepository
import com.nectada.service.PermissionSnapshot
import com.nectada.service.ServicePermissions
import com.nectada.ui.MainScreen
import com.nectada.ui.NectAdaTheme
import com.nectada.ui.OledDockOverlay

class MainActivity : ComponentActivity() {

    private var permissionsState by mutableStateOf(
        PermissionSnapshot(
            micGranted = false,
            cameraGranted = false,
            notificationsGranted = false
        )
    )

    private val singlePermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) {
        refreshPermissions()
        if (LinkStateRepository.state.value.serviceRunning) {
            // Re-invoke startForeground while visible so newly granted Mic/Camera FGS types attach cleanly.
            startLinkService()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        refreshPermissions()
        val trust = AndroidTrustStore(applicationContext)
        LinkStateRepository.update {
            it.copy(
                localIp = NetworkInfo.getLocalIpv4Address(),
                usbTetherIp = NetworkInfo.getUsbTetherInterface()?.ip,
                trustedPcCount = trust.trustedCount()
            )
        }

        setContent {
            NectAdaTheme {
                val uiState by LinkStateRepository.state.collectAsStateWithLifecycle()

                if (uiState.oledBlackout) {
                    OledDockOverlay(
                        state = uiState,
                        onDockAction = { action ->
                            LinkForegroundService.sendDockAction(action)
                        },
                        onRunStratagem = { seq, useArrows ->
                            LinkForegroundService.sendRunStratagem(seq, useArrows)
                        },
                        onRunCustomMacro = { macroId ->
                            LinkForegroundService.sendRunCustomMacro(macroId)
                        },
                        onHidMouseMove = { dx, dy ->
                            LinkForegroundService.sendHidMouseMove(dx, dy)
                        },
                        onHidMouseMoveAbs = { xNorm, yNorm ->
                            LinkForegroundService.sendHidMouseMoveAbs(xNorm, yNorm)
                        },
                        onHidTouchContact = { contactId, phase, xNorm, yNorm ->
                            LinkForegroundService.sendHidTouchContact(contactId, phase, xNorm, yNorm)
                        },
                        onHidMouseButton = { button, pressed ->
                            LinkForegroundService.sendHidMouseButton(button, pressed)
                        },
                        onHidMouseWheel = { deltaX, deltaY ->
                            LinkForegroundService.sendHidMouseWheel(deltaX, deltaY)
                        },
                        onHidKey = { scan, extended, pressed ->
                            LinkForegroundService.sendHidKey(scan, extended, pressed)
                        },
                        onHidReleaseAll = {
                            LinkForegroundService.sendHidReleaseAll()
                        },
                        onInputText = { text ->
                            LinkForegroundService.sendInputText(text)
                        },
                        onRequestDisplayKeyframe = {
                            LinkForegroundService.sendRequestDisplayKeyframe()
                        },
                        onSetDisplayActive = { enabled ->
                            LinkForegroundService.sendSetDisplayActive(enabled)
                        },
                        onExit = {
                            LinkStateRepository.setOledBlackout(false)
                            LinkForegroundService.notifyDockModeChanged()
                        }
                    )
                } else {
                    MainScreen(
                        state = uiState,
                        permissions = permissionsState,
                        onToggleService = {
                            if (uiState.serviceRunning) {
                                stopLinkService()
                            } else {
                                startLinkService()
                            }
                        },
                        onRotatePin = {
                            rotatePin()
                        },
                        onUnpairAll = {
                            unpairAllPcs()
                        },
                        onEnterBlackout = {
                            LinkStateRepository.setOledBlackout(true)
                            LinkForegroundService.notifyDockModeChanged()
                        },
                        onOpenUsbTethering = {
                            openUsbTetheringSettings()
                        },
                        onRequestMicPermission = {
                            singlePermissionLauncher.launch(Manifest.permission.RECORD_AUDIO)
                        },
                        onRequestCameraPermission = {
                            singlePermissionLauncher.launch(Manifest.permission.CAMERA)
                        },
                        onRequestNotificationPermission = {
                            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                                singlePermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                            }
                        }
                    )
                }
            }
        }
    }

    override fun onResume() {
        super.onResume()
        refreshPermissions()
        LinkStateRepository.update {
            it.copy(
                localIp = NetworkInfo.getLocalIpv4Address(),
                usbTetherIp = NetworkInfo.getUsbTetherInterface()?.ip
            )
        }
    }

    private fun openUsbTetheringSettings() {
        val candidates = listOf(
            Intent("android.settings.TETHER_SETTINGS"),
            Intent().setClassName("com.android.settings", "com.android.settings.TetherSettings"),
            Intent(Settings.ACTION_WIRELESS_SETTINGS),
            Intent(Settings.ACTION_SETTINGS)
        )
        for (intent in candidates) {
            val launched = runCatching {
                startActivity(intent)
                true
            }.getOrDefault(false)
            if (launched) return
        }
    }

    private fun refreshPermissions() {
        permissionsState = ServicePermissions.snapshot(this)
    }

    private fun startLinkService() {
        val intent = Intent(this, LinkForegroundService::class.java).apply {
            action = LinkForegroundService.ACTION_START
        }
        ContextCompat.startForegroundService(this, intent)
    }

    private fun stopLinkService() {
        val intent = Intent(this, LinkForegroundService::class.java).apply {
            action = LinkForegroundService.ACTION_STOP
        }
        startService(intent)
    }

    private fun rotatePin() {
        if (LinkStateRepository.state.value.serviceRunning) {
            val intent = Intent(this, LinkForegroundService::class.java).apply {
                action = LinkForegroundService.ACTION_ROTATE_PIN
            }
            startService(intent)
        }
    }

    private fun unpairAllPcs() {
        if (LinkStateRepository.state.value.serviceRunning) {
            val intent = Intent(this, LinkForegroundService::class.java).apply {
                action = LinkForegroundService.ACTION_UNPAIR_ALL
            }
            startService(intent)
        } else {
            AndroidTrustStore(applicationContext).clearAll()
            LinkStateRepository.update {
                it.copy(trustedPcCount = 0, statusDetail = "All trusted PCs revoked")
            }
        }
    }
}
