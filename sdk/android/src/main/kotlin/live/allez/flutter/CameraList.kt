package live.allez.flutter

import android.content.Context
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager

/**
 * The cameras with the ids that open them. The WebRTC plugin lists cameras
 * by their position instead, which is another camera on phones that don't
 * number theirs 0, 1, 2.
 */
object CameraList {
    /** Null when WebRTC uses the old camera API, where a name opens a camera. */
    fun read(context: Context): List<Map<String, String>>? {
        val manager = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        return try {
            manager.cameraIdList.map { id ->
                val about = manager.getCameraCharacteristics(id)
                // The same test as WebRTC's Camera2Enumerator.isSupported.
                val level = about.get(CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL)
                if (level == CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL_LEGACY) return null
                val facing = when (about.get(CameraCharacteristics.LENS_FACING)) {
                    CameraCharacteristics.LENS_FACING_FRONT -> "front"
                    CameraCharacteristics.LENS_FACING_BACK -> "back"
                    else -> "external"
                }
                mapOf("kind" to "videoinput", "deviceId" to id, "label" to "", "facing" to facing)
            }
        } catch (e: CameraAccessException) {
            null
        }
    }
}
