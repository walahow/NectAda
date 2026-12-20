package com.nectada.service

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.Build
import androidx.core.content.ContextCompat

data class PermissionSnapshot(
    val micGranted: Boolean,
    val cameraGranted: Boolean,
    val notificationsGranted: Boolean
) {
    val notificationsRequired: Boolean
        get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
}

object ServicePermissions {
    fun snapshot(context: Context): PermissionSnapshot {
        val mic = hasMic(context)
        val cam = hasCamera(context)
        val notif = hasNotifications(context)
        return PermissionSnapshot(mic, cam, notif)
    }

    fun hasMic(context: Context): Boolean {
        return ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.RECORD_AUDIO
        ) == PackageManager.PERMISSION_GRANTED
    }

    fun hasCamera(context: Context): Boolean {
        return ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.CAMERA
        ) == PackageManager.PERMISSION_GRANTED
    }

    fun hasNotifications(context: Context): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.POST_NOTIFICATIONS
            ) == PackageManager.PERMISSION_GRANTED
        } else {
            true
        }
    }

    /**
     * Builds the foreground service type bitmask safe for Android 14/15/16 (API 34+).
     * Only attaches MICROPHONE or CAMERA when the corresponding runtime permission is granted,
     * preventing SecurityException crashes on strict FGS enforcement.
     */
    fun foregroundServiceTypes(
        context: Context,
        includeMicIfGranted: Boolean = true,
        includeCameraIfGranted: Boolean = true
    ): Int {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
            } else {
                0
            }
        }
        var mask = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
        if (includeMicIfGranted && hasMic(context)) {
            mask = mask or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
        }
        if (includeCameraIfGranted && hasCamera(context)) {
            mask = mask or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
        }
        return mask
    }
}
