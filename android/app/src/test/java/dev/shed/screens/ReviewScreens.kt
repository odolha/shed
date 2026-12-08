package dev.shed.screens

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performTextInput
import com.github.takahirom.roborazzi.captureScreenRoboImage
import dev.shed.api.AiActivity
import dev.shed.api.AiAssistant
import dev.shed.api.AiEntry
import dev.shed.api.AiInfo
import dev.shed.api.AiTab
import dev.shed.api.AiUser
import dev.shed.api.AskTurn
import dev.shed.api.Bench
import dev.shed.api.Call
import dev.shed.api.Diff
import dev.shed.api.DiffLine
import dev.shed.api.DiffLineKind
import dev.shed.api.Hunk
import dev.shed.api.Policy
import dev.shed.api.Reply
import dev.shed.api.Review
import dev.shed.api.ReviewChange
import dev.shed.api.ReviewRepo
import dev.shed.api.Tab
import dev.shed.api.TabKind
import dev.shed.api.WorkspaceInfo
import dev.shed.api.WorkspaceState
import dev.shed.data.ThemeChoice
import dev.shed.ui.LocalSession
import dev.shed.ui.ai.AiTabActions
import dev.shed.ui.ai.AiTabData
import dev.shed.ui.ai.AiTabView
import dev.shed.ui.ai.ReviewClosed
import dev.shed.ui.ai.ReviewPanel
import dev.shed.ui.common.nowSeconds
import dev.shed.ui.theme.ShedTheme
import org.junit.After
import org.junit.Before
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.util.concurrent.CopyOnWriteArrayList

/**
 * The AI tab's Conversation | Review switch, the review in place with a
 * repository outside the tab's folders, and Ask: a question about a file
 * answered in its thread (by a pretend workspace).
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-xxhdpi")
class ReviewScreens {
    @get:Rule val compose = createComposeRule()

    private val now = nowSeconds()
    private val home = "/home/you"
    private val ai = AiTab(folder = "$home/shed", session = "s1", mode = "default", activity = AiActivity.Idle)
    private val state = WorkspaceState(
        host = "laptop",
        benches = listOf(Bench("b1", "shed", "blue", cwd = "$home/shed", tabs = listOf(Tab("t1", title = "AI", kind = TabKind.Ai(ai))), activeTab = "t1")),
        closed = emptyList(),
        home = home,
    )
    private val asked = CopyOnWriteArrayList<Call>()
    private var thread = listOf<AskTurn>()
    /** The review has a file changed meanwhile, and says it shows less (an older session). */
    private var meanwhile = false

    private fun line(kind: DiffLineKind, text: String, old: Int?, new: Int?) = DiffLine(kind, text, old?.toUInt(), new?.toUInt())

    private fun review() = Review(
        repos = listOf(
            ReviewRepo(
                "$home/shed",
                changes = listOf(
                    ReviewChange(
                        "$home/shed|worktree|src/bench.rs", "src/bench.rs", "uncommitted", "M", false,
                        diff = Diff(listOf(Hunk("@@ -14,2 +14,5 @@", listOf(
                            line(DiffLineKind.Context, "    }", 14, 14),
                            line(DiffLineKind.Added, "    pub fn len(&self) -> usize {", null, 15),
                            line(DiffLineKind.Added, "        self.tabs.len()", null, 16),
                            line(DiffLineKind.Added, "    }", null, 17),
                            line(DiffLineKind.Context, "}", 15, 18),
                        )))),
                        thread = thread,
                    ),
                ) + listOfNotNull(
                    ReviewChange("$home/shed|worktree|notes.txt", "notes.txt", "uncommitted", "?", false, diff = Diff(emptyList()), meanwhile = true).takeIf { meanwhile },
                ),
            ),
            ReviewRepo(
                "$home/site",
                changes = listOf(ReviewChange("$home/site|worktree|news.md", "news.md", "uncommitted", "M", false, diff = Diff(emptyList()))),
                outside = true,
            ),
        ),
        fallback = if (meanwhile) "older" else null,
    )

    private val nexus = FakeNexus(WorkspaceInfo("w1", "laptop", true, now.toUInt(), Policy.Full, "0.9.0"), state, answer = { call ->
        asked += call
        when (call) {
            is Call.AiReview -> Reply.Review(review())
            is Call.AiAsk -> {
                val answer = "It adds `Bench::len`, used by the tab bar."
                thread = thread + AskTurn(call.content.question, answer)
                Reply.Text(answer)
            }
            else -> Reply.Done
        }
    })

    @Before fun setUp() = ReviewClosed.clear()

    @After fun tearDown() = nexus.close()

    private val actions = AiTabActions(
        send = {}, upload = { name, _ -> "/tmp/$name" }, loadPicture = {}, back = {}, sessions = {}, review = {},
        drafts = {}, git = {}, copyAll = {}, userAction = { _, _, _ -> }, picture = {}, timer = {},
    )

    private fun show() {
        val data = AiTabData(
            ws = "w1", tab = "t1", title = "Count the tabs", subtitle = "shed · AI", accent = Color(0xFF5C9DFF), ai = ai,
            entries = listOf(AiEntry.User(AiUser("Give benches a tab count.", at = (now - 600).toUInt())), AiEntry.Assistant(AiAssistant("Added `Bench::len`."))),
            status = null, limits = null, info = AiInfo(emptyList(), emptyList()), pictures = emptyMap(), ended = false, canChange = true, home = home, drafts = 0,
        )
        compose.setContent {
            CompositionLocalProvider(LocalSession provides nexus.session) {
                ShedTheme(ThemeChoice.Dark) {
                    AiTabView(data, actions, { nowSeconds() }, review = { modifier, onCount -> ReviewPanel("w1", "t1", modifier, onCount) })
                }
            }
        }
    }

    private fun waitFor(text: String) {
        compose.waitUntil(10_000) { compose.onAllNodes(hasText(text, substring = true, ignoreCase = true)).fetchSemanticsNodes().isNotEmpty() }
    }

    private fun gone(text: String) {
        compose.waitUntil(10_000) { compose.onAllNodes(hasText(text)).fetchSemanticsNodes().isEmpty() }
    }

    /** Each repository a row of its own that closes and opens; Collapse All and Expand All in the menu; kept while the app runs. */
    @Test fun repositoriesCloseAndOpen() {
        show()
        waitFor("Conversation")
        compose.onNodeWithText("Review").performClick()
        waitFor("news.md")
        // Its numbers on its row: lines added, and how many are viewed.
        compose.onNodeWithText("+3").assertExists()
        compose.onAllNodesWithText("0/1 viewed").assertCountEquals(2)
        // The outside repository closes: its change goes, its row stays.
        compose.onNodeWithText("site").performClick()
        gone("news.md")
        compose.onNodeWithText("src/bench.rs").assertExists()
        compose.waitForIdle()
        captureScreenRoboImage(screenshot("review-closed-dark"))

        compose.onNodeWithContentDescription("More for the review").performClick()
        compose.onNodeWithText("Collapse All").performClick()
        gone("src/bench.rs")
        compose.onNodeWithText("shed").assertExists()
        compose.onNodeWithContentDescription("More for the review").performClick()
        compose.onNodeWithText("Expand All").performClick()
        waitFor("news.md")
        assertEquals(emptySet<String>(), ReviewClosed.of("w1", "t1"))

        // Closed again when the review opens again.
        compose.onNodeWithText("shed").performClick()
        gone("src/bench.rs")
        assertEquals(setOf("$home/shed"), ReviewClosed.of("w1", "t1"))
    }

    /** What changed meanwhile, not by the session: a group closed at first, not counted; and the note when less is shown. */
    @Test fun changesMadeMeanwhileAreAGroupClosedAtFirst() {
        meanwhile = true
        show()
        waitFor("Conversation")
        compose.onNodeWithText("Review").performClick()
        waitFor("Changed meanwhile, not by this session")
        waitFor("Older session: only files Claude edited itself are shown")
        waitFor("Review (2)")
        compose.onAllNodesWithText("notes.txt").assertCountEquals(0)
        compose.onAllNodesWithText("0/1 viewed").assertCountEquals(2)
        compose.onNodeWithText("Changed meanwhile, not by this session").performClick()
        waitFor("notes.txt")
    }

    @Test fun theSwitchShowsTheReviewAndAskAnswersInAThread() {
        show()
        waitFor("Conversation")
        compose.onNodeWithText("Added", substring = true).assertExists()
        compose.onNodeWithText("Review").performClick()
        waitFor("outside this tab's folders")
        waitFor("Review (2)")

        compose.onAllNodesWithText("Ask")[0].performClick()
        waitFor("Ask about src/bench.rs")
        compose.onNode(hasSetTextAction()).performTextInput("What is it for?")
        // Sent from the keyboard.
        compose.onNode(hasSetTextAction()).performImeAction()
        waitFor("used by the tab bar")
        val ask = asked.filterIsInstance<Call.AiAsk>().single().content
        assertEquals("$home/shed|worktree|src/bench.rs", ask.about)
        assertEquals("What is it for?", ask.question)
        compose.waitForIdle()
        captureScreenRoboImage(screenshot("review-ask-dark"))

        // Back to the conversation.
        compose.onNodeWithText("Conversation").performClick()
        waitFor("Added")
    }
}
