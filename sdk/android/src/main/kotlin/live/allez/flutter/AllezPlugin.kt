package live.allez.flutter

import android.content.Context
import android.content.Intent
import android.os.Build
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel

/**
 * Background publishing: starts and stops [PublishService], the
 * foreground service that keeps the camera and microphone working while
 * the app is in the background. Also lists the cameras ([CameraList]).
 * Driven by the Dart SDK.
 */
class AllezPlugin : FlutterPlugin, MethodChannel.MethodCallHandler {
    private lateinit var channel: MethodChannel
    private lateinit var devices: MethodChannel
    private lateinit var context: Context

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        context = binding.applicationContext
        channel = MethodChannel(binding.binaryMessenger, "allez/background")
        channel.setMethodCallHandler(this)
        devices = MethodChannel(binding.binaryMessenger, "allez/devices")
        devices.setMethodCallHandler { call, result ->
            if (call.method == "cameras") result.success(CameraList.read(context)) else result.notImplemented()
        }
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        channel.setMethodCallHandler(null)
        devices.setMethodCallHandler(null)
        context.stopService(Intent(context, PublishService::class.java))
    }

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        val intent = Intent(context, PublishService::class.java)
        when (call.method) {
            "start" -> {
                intent.putExtra(PublishService.CAMERA, call.argument<Boolean>("camera") ?: false)
                intent.putExtra(PublishService.MICROPHONE, call.argument<Boolean>("microphone") ?: false)
                intent.putExtra(PublishService.TITLE, call.argument<String>("title") ?: "Live")
                intent.putExtra(PublishService.TEXT, call.argument<String>("text") ?: "")
                try {
                    // Must happen while the app is visible (Android 12+).
                    if (Build.VERSION.SDK_INT >= 26) context.startForegroundService(intent) else context.startService(intent)
                    result.success(null)
                } catch (e: Exception) {
                    result.error("start_failed", e.message, null)
                }
            }
            "stop" -> {
                context.stopService(intent)
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }
}
