package live.allez.flutter

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log

/**
 * A foreground service of type camera and/or microphone while the app
 * publishes: Android stops background apps' camera within
 * seconds and mutes their microphone; a foreground service with these
 * types keeps both, and shows the user a notification.
 */
class PublishService : Service() {
    companion object {
        const val CAMERA = "camera"
        const val MICROPHONE = "microphone"
        const val TITLE = "title"
        const val TEXT = "text"
        private const val CHANNEL = "allez_publishing"
        private const val ID = 0x11FE
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val camera = intent?.getBooleanExtra(CAMERA, false) ?: false
        val microphone = intent?.getBooleanExtra(MICROPHONE, false) ?: false
        val notification = notification(intent?.getStringExtra(TITLE) ?: "Live", intent?.getStringExtra(TEXT) ?: "")
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                var types = 0
                if (camera) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
                if (microphone) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
                startForeground(ID, notification, types)
            } else {
                startForeground(ID, notification)
            }
        } catch (e: Exception) {
            // Not allowed now (started from the background, or a permission
            // missing): publishing carries on in the foreground only.
            Log.w("allez", "background publishing unavailable: ${e.message}")
            stopSelf()
        }
        return START_NOT_STICKY
    }

    /** The app was swiped away: nothing left to keep alive. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        stopSelf()
    }

    private fun notification(title: String, text: String): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel(CHANNEL, "Live", NotificationManager.IMPORTANCE_LOW))
        val open = packageManager.getLaunchIntentForPackage(packageName)?.let {
            PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE)
        }
        return Notification.Builder(this, CHANNEL)
            .setContentTitle(title)
            .setContentText(text)
            .setSmallIcon(android.R.drawable.presence_video_online)
            .setOngoing(true)
            .setContentIntent(open)
            .build()
    }
}
