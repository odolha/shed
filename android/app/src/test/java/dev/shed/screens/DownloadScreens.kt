package dev.shed.screens

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.navigation.compose.rememberNavController
import com.github.takahirom.roborazzi.captureScreenRoboImage
import dev.shed.api.Bench
import dev.shed.api.Call
import dev.shed.api.FileBytes
import dev.shed.api.FileContent
import dev.shed.api.FileKind
import dev.shed.api.FolderEntry
import dev.shed.api.MAX_FILE_CHUNK
import dev.shed.api.Policy
import dev.shed.api.ProjectTab
import dev.shed.api.Reply
import dev.shed.api.Tab
import dev.shed.api.TabKind
import dev.shed.api.WorkspaceInfo
import dev.shed.api.WorkspaceState
import dev.shed.data.DownloadSink
import dev.shed.data.ThemeChoice
import dev.shed.ui.LocalSession
import dev.shed.ui.common.nowSeconds
import dev.shed.ui.project.DownloadState
import dev.shed.ui.project.Downloads
import dev.shed.ui.project.ProjectScreen
import dev.shed.ui.theme.ShedTheme
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.util.Base64
import java.util.concurrent.CopyOnWriteArrayList

/**
 * A PDF in a project: the phone cannot show it, so its screen offers
 * Download, then Open; the tree's long press offers Download for files.
 * Pieces come from a pretend workspace and go to a folder of the test's.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-xxhdpi")
class DownloadScreens {
    @get:Rule val compose = createComposeRule()
    @get:Rule val tmp = TemporaryFolder()

    private val now = nowSeconds()
    private val home = "/home/you"
    private val project = ProjectTab("$home/shed")
    private val projectTab = Tab("t2", title = "shed", kind = TabKind.Project(project))
    private val bench = Bench("b1", "shed", "blue", cwd = "$home/shed", tabs = listOf(projectTab), activeTab = "t2")
    private val state = WorkspaceState(host = "laptop", benches = listOf(bench), closed = emptyList(), home = home)
    private val files = listOf(FolderEntry("docs", true), FolderEntry("Cargo.toml", false), FolderEntry("manual.pdf", false))
    // Two pieces and a bit.
    private val pdf = ByteArray(2 * MAX_FILE_CHUNK.toInt() + 4321) { (it % 241).toByte() }
    private val calls = CopyOnWriteArrayList<Call>()
    private var nexus: FakeNexus? = null
    private val before = Downloads.sink

    @Before fun toFolder() {
        Downloads.sink = {
            object : DownloadSink {
                override fun create(name: String, mediaType: String) =
                    File(tmp.root, name).let { DownloadSink.Target(it.toURI().toString(), it.outputStream()) }
                override fun finish(target: DownloadSink.Target) = File(java.net.URI(target.uri)).name
                override fun discard(target: DownloadSink.Target) { File(java.net.URI(target.uri)).delete() }
            }
        }
    }

    @After fun tearDown() {
        for (key in Downloads.states.value.keys) Downloads.cancel(key)
        Downloads.sink = before
        nexus?.close()
    }

    private fun piece(call: Call.ReadFileBytes): Reply {
        val from = call.content.offset!!.toInt()
        val to = minOf(from + call.content.len.toInt(), pdf.size)
        val data = Base64.getEncoder().encodeToString(pdf.copyOfRange(from, to))
        return Reply.FileBytes(FileBytes(data, from.toDouble(), pdf.size.toDouble(), 1.7e12, "application/pdf", to == pdf.size))
    }

    private fun show() {
        val fake = FakeNexus(
            WorkspaceInfo("w1", "laptop", true, now.toUInt(), Policy.Full, "0.9.0"),
            state,
            answer = { call ->
                calls.add(call)
                when (call) {
                    is Call.ListFolder -> Reply.Folder(if (call.content.path.isEmpty()) files else emptyList())
                    is Call.ReadFile -> Reply.File(FileContent("manual.pdf", FileKind.Binary, null, null, null, null, pdf.size.toDouble()))
                    is Call.ReadFileBytes -> piece(call)
                    else -> Reply.Done
                }
            },
        )
        nexus = fake
        compose.setContent {
            CompositionLocalProvider(LocalSession provides fake.session) {
                ShedTheme(ThemeChoice.Dark) { ProjectScreen(rememberNavController(), "w1", bench, projectTab, project) }
            }
        }
    }

    private fun waitFor(text: String) {
        compose.waitUntil(10_000) { compose.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes().isNotEmpty() }
    }

    private fun downloaded(): Boolean {
        val states = Downloads.states.value.values
        val failed = states.filterIsInstance<DownloadState.Failed>().firstOrNull()
        if (failed != null) throw AssertionError("the download failed: ${failed.message}")
        return states.any { it is DownloadState.Done }
    }

    @Test fun aPdfOffersDownloadThenOpen() {
        show()
        waitFor("manual.pdf")
        compose.onNodeWithText("manual.pdf").performClick()
        waitFor("cannot be shown here")
        // In place of the note alone: Download (and the top bar's, for every file).
        compose.onNode(hasText("Download") and hasClickAction()).assertExists()
        compose.onNode(hasContentDescription("Download")).assertExists()
        compose.waitForIdle()
        captureScreenRoboImage(screenshot("download-pdf-dark"))

        compose.onNode(hasText("Download") and hasClickAction()).performClick()
        compose.waitUntil(10_000) { downloaded() }
        waitFor("is in Downloads")
        // Open in place of Download, and on the download's row.
        compose.onAllNodes(hasText("Open") and hasClickAction()).assertCountEquals(2)
        assertArrayEquals(pdf, File(tmp.root, "manual.pdf").readBytes())
        val asked = calls.filterIsInstance<Call.ReadFileBytes>().map { it.content }
        assertEquals(listOf(0.0, MAX_FILE_CHUNK.toDouble(), 2.0 * MAX_FILE_CHUNK.toDouble()), asked.map { it.offset })
        assertTrue(asked.all { it.path == "manual.pdf" && it.tab == "t2" && it.len == MAX_FILE_CHUNK })
        compose.waitForIdle()
        captureScreenRoboImage(screenshot("download-pdf-done-dark"))
    }

    @Test fun theTreeDownloadsFilesNotFolders() {
        show()
        waitFor("manual.pdf")
        compose.onNodeWithText("docs").performTouchInput { longClick() }
        compose.waitForIdle()
        assertTrue(compose.onAllNodes(hasText("Download")).fetchSemanticsNodes().isEmpty())
        compose.onNodeWithText("Copy Path").performClick()
        compose.onNodeWithText("manual.pdf").performTouchInput { longClick() }
        waitFor("Download")
        compose.onNodeWithText("Download").performClick()
        compose.waitUntil(10_000) { downloaded() }
        waitFor("is in Downloads")
        assertArrayEquals(pdf, File(tmp.root, "manual.pdf").readBytes())
    }
}
