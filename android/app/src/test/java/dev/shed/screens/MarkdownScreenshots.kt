package dev.shed.screens

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.util.Base64
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.navigation.compose.rememberNavController
import com.github.takahirom.roborazzi.captureScreenRoboImage
import dev.shed.api.Bench
import dev.shed.api.Call
import dev.shed.api.FileContent
import dev.shed.api.FileKind
import dev.shed.api.FolderEntry
import dev.shed.api.Highlight
import dev.shed.api.MarkdownPicture
import dev.shed.api.MarkdownPictureKind
import dev.shed.api.Picture
import dev.shed.api.Policy
import dev.shed.api.ProjectTab
import dev.shed.api.Reply
import dev.shed.api.Tab
import dev.shed.api.TabKind
import dev.shed.api.WorkspaceInfo
import dev.shed.api.WorkspaceState
import dev.shed.data.ThemeChoice
import dev.shed.ui.LocalSession
import dev.shed.ui.common.nowSeconds
import dev.shed.ui.project.MdCache
import dev.shed.ui.project.MdModes
import dev.shed.ui.project.ProjectScreen
import dev.shed.ui.theme.ShedTheme
import org.junit.After
import org.junit.Before
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.ByteArrayOutputStream
import java.util.concurrent.CopyOnWriteArrayList

/**
 * A README in its View, dark and light: an alert, coloured code, a table, a
 * diagram (a pretend one, as the workspace would draw it), tasks and a
 * footnote; and its text after the toggle. Pictures to look at.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-xxhdpi")
class MarkdownScreenshots {
    @get:Rule val compose = createComposeRule()

    private val now = nowSeconds()
    private val home = "/home/you"
    private val project = ProjectTab("$home/shed")
    private val projectTab = Tab("t2", title = "shed", kind = TabKind.Project(project))
    private val bench = Bench("b1", "shed", "blue", cwd = "$home/shed", tabs = listOf(projectTab), activeTab = "t2")
    private val state = WorkspaceState(host = "laptop", benches = listOf(bench), closed = emptyList(), home = home)
    private val files = listOf(FolderEntry("docs", true), FolderEntry("src", true), FolderEntry("Cargo.toml", false), FolderEntry("README.md", false))

    private val readme = """
        # Shed

        A workbench for Linux and macOS: per project a **bench** with its own window, colour and tabs[^tabs].

        > [!TIP]
        > Benches keep running while their windows are closed.

        ```rust
        fn main() {
            println!("hello, {}", 42);
        }
        ```

        | Binary | What | Size |
        |:-------|:-----|-----:|
        | `shed` | windows and the CLI | 98 MB |
        | `shedd` | the keeper | 21 MB |

        ## How it fits

        ```mermaid
        flowchart LR
          shed --> shedd
        ```

        - [x] Benches and tabs
        - [ ] Windows on WSL

        See [the guide](docs/guide.md#keys) and ${'$'}e^{i\pi} + 1 = 0${'$'}.

        [^tabs]: Terminals, projects, AI tabs and remote shells.
    """.trimIndent()

    private val calls = CopyOnWriteArrayList<Call>()
    private var nexus: FakeNexus? = null

    @Before fun fresh() {
        // What another test drew is kept for the app's run: each draws its own.
        MdCache.drawings.clear()
        MdCache.colours.clear()
    }

    @After fun tearDown() {
        nexus?.close()
        MdModes.setText("w1", "t2", "README.md", false)
    }

    /** A pretend diagram: two boxes and an arrow, in the colours asked for. */
    private fun diagram(call: Call.RenderMarkdownPicture): Reply {
        val (w, h, s) = Triple(300, 90, call.content.scale)
        val bitmap = Bitmap.createBitmap((w * s).toInt(), (h * s).toInt(), Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        val color = { hex: String -> android.graphics.Color.parseColor(hex) }
        val colors = call.content.colors!!
        canvas.drawColor(color(colors.background))
        val ink = Paint(Paint.ANTI_ALIAS_FLAG).apply { this.color = color(colors.text); style = Paint.Style.STROKE; strokeWidth = 1.5f * s }
        val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { this.color = color(colors.text); alpha = 24 }
        val words = Paint(Paint.ANTI_ALIAS_FLAG).apply { this.color = color(colors.text); textSize = 14f * s; textAlign = Paint.Align.CENTER }
        val arrow = Paint(Paint.ANTI_ALIAS_FLAG).apply { this.color = color(colors.accent); strokeWidth = 2f * s }
        for ((x, label) in listOf(20f to "shed", 190f to "shedd")) {
            val r = RectF(x * s, 25f * s, (x + 90f) * s, 65f * s)
            canvas.drawRoundRect(r, 6f * s, 6f * s, fill)
            canvas.drawRoundRect(r, 6f * s, 6f * s, ink)
            canvas.drawText(label, r.centerX(), r.centerY() + 5f * s, words)
        }
        canvas.drawLine(112f * s, 45f * s, 186f * s, 45f * s, arrow)
        canvas.drawLine(186f * s, 45f * s, 178f * s, 39f * s, arrow)
        canvas.drawLine(186f * s, 45f * s, 178f * s, 51f * s, arrow)
        val out = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
        return Reply.MarkdownPicture(MarkdownPicture(Picture("image/png", Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)), w.toFloat(), h.toFloat()))
    }

    /** Rust's colours, as the workspace would give them. */
    private fun colours(code: String): List<List<Highlight>> = code.split('\n').map { line ->
        buildList {
            Regex("\\bfn\\b").find(line)?.let { add(Highlight(it.range.first.toUInt(), (it.range.last + 1).toUInt(), "keyword")) }
            Regex("\\w+!").find(line)?.let { add(Highlight(it.range.first.toUInt(), (it.range.last + 1).toUInt(), "function")) }
            Regex("\"[^\"]*\"").find(line)?.let { add(Highlight(it.range.first.toUInt(), (it.range.last + 1).toUInt(), "string")) }
            Regex("\\b\\d+\\b").find(line)?.let { add(Highlight(it.range.first.toUInt(), (it.range.last + 1).toUInt(), "number")) }
        }.sortedBy { it.start }
    }

    private fun shoot(theme: ThemeChoice, name: String, then: () -> Unit = {}) {
        val fake = FakeNexus(
            WorkspaceInfo("w1", "laptop", true, now.toUInt(), Policy.Full, "0.9.0"),
            state,
            answer = { call ->
                calls.add(call)
                when (call) {
                    is Call.ListFolder -> Reply.Folder(if (call.content.path.isEmpty()) files else emptyList())
                    is Call.ReadFile -> Reply.File(FileContent("README.md", FileKind.Text, readme, "Markdown", emptyList(), null, readme.length.toDouble()))
                    is Call.RenderMarkdownPicture -> diagram(call)
                    is Call.HighlightCode -> Reply.CodeHighlights(call.content.blocks.map { colours(it.code) })
                    else -> Reply.Done
                }
            },
        )
        nexus = fake
        compose.setContent {
            CompositionLocalProvider(LocalSession provides fake.session) {
                ShedTheme(theme) { ProjectScreen(rememberNavController(), "w1", bench, projectTab, project) }
            }
        }
        waitFor("README.md")
        compose.onNodeWithText("README.md").performClick()
        waitFor("How it fits")
        compose.waitUntil(10_000) { calls.any { it is Call.RenderMarkdownPicture } }
        then()
        compose.waitForIdle()
        Thread.sleep(300)
        compose.waitForIdle()
        captureScreenRoboImage(screenshot("markdown-$name-${theme.name.lowercase()}"))
    }

    private fun waitFor(text: String) {
        compose.waitUntil(10_000) { compose.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes().isNotEmpty() }
    }

    @Test fun readmeDark() = shoot(ThemeChoice.Dark, "readme") {
        val drawn = calls.filterIsInstance<Call.RenderMarkdownPicture>().first().content
        assertTrue(drawn.kind == MarkdownPictureKind.Mermaid && drawn.dark && drawn.source.startsWith("flowchart LR"))
        assertTrue(calls.any { it is Call.HighlightCode })
    }

    @Test fun readmeLight() = shoot(ThemeChoice.Light, "readme") {
        assertTrue(calls.filterIsInstance<Call.RenderMarkdownPicture>().none { it.content.dark })
    }

    /** The toggle: the file's text, numbered and coloured as any file. */
    @Test fun textDark() = shoot(ThemeChoice.Dark, "text") {
        compose.onNodeWithText("Text").performClick()
        waitFor("[!TIP]")
    }
}
