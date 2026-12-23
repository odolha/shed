package dev.shed

import android.Manifest
import android.content.Intent
import android.net.Uri
import android.provider.MediaStore
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/**
 * The pickers opened from the app's own activity. It is a FragmentActivity
 * (the unlock prompt needs one), and those of old `androidx.fragment`
 * versions refuse the request codes activity results use ("Can only use
 * lower 16 bits for requestCode"): attaching anything crashed the app.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class PickersTest {
    private val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()

    private fun started(): Intent? = shadowOf(activity).nextStartedActivityForResult?.intent

    @Test fun filesOpen() {
        val pick = activity.activityResultRegistry.register("files", ActivityResultContracts.OpenMultipleDocuments()) {}
        pick.launch(arrayOf("*/*"))
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, started()?.action)
    }

    @Test fun picturesOpen() {
        val pick = activity.activityResultRegistry.register("pictures", ActivityResultContracts.PickVisualMedia()) {}
        pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
        assertNotNull(started())
    }

    @Test fun theCameraOpens() {
        val camera = activity.activityResultRegistry.register("camera", ActivityResultContracts.TakePicture()) {}
        camera.launch(Uri.parse("content://dev.shed.files/camera/photo.jpg"))
        assertEquals(MediaStore.ACTION_IMAGE_CAPTURE, started()?.action)
    }

    @Test fun theNotificationPermissionIsAsked() {
        val ask = activity.activityResultRegistry.register("permission", ActivityResultContracts.RequestPermission()) {}
        ask.launch(Manifest.permission.POST_NOTIFICATIONS)
        assertNotNull(shadowOf(activity).lastRequestedPermission)
    }
}
