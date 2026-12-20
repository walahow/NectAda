package com.nectada

import android.Manifest
import android.content.Intent
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.nectada.net.NetworkInfo
import com.nectada.service.LinkForegroundService
import com.nectada.service.LinkStateRepository
import com.nectada.service.PermissionSnapshot
import com.nectada.service.ServicePermissions
import com.nectada.ui.MainScreen
import com.nectada.ui.NectAdaTheme
import com.nectada.ui.OledBlackoutOverlay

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
        LinkStateRepository.update { it.copy(localIp = NetworkInfo.getLocalIpv4Address()) }

        setContent {
            NectAdaTheme {
                val uiState by LinkStateRepository.state.collectAsStateWithLifecycle()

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
                    onEnterBlackout = {
                        LinkStateRepository.setOledBlackout(true)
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

                if (uiState.oledBlackout) {
                    OledBlackoutOverlay(
                        isLinked = uiState.isLinked,
                        onWake = { LinkStateRepository.setOledBlackout(false) }
                    )
                }
            }
        }
    }

    override fun onResume() {
        super.onResume()
        refreshPermissions()
        LinkStateRepository.update { it.copy(localIp = NetworkInfo.getLocalIpv4Address()) }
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
}
