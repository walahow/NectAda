package com.nectada

import android.app.Application
import com.nectada.service.LinkForegroundService

class NectAdaApp : Application() {
    override fun onCreate() {
        super.onCreate()
        LinkForegroundService.ensureNotificationChannel(this)
    }
}
