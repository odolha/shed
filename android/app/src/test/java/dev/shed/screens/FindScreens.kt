package dev.shed.screens

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isFocused
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performTextInput
import androidx.navigation.compose.rememberNavController
import com.github.takahirom.roborazzi.captureScreenRoboImage
import dev.shed.api.AiActivity
import dev.shed.api.AiAssistant
import dev.shed.api.AiEntry
import dev.shed.api.AiFound
import dev.shed.api.AiFoundConversation
import dev.shed.api.AiFoundHit
import dev.shed.api.AiInfo
import dev.shed.api.AiOpenSession
import dev.shed.api.AiSession
import dev.shed.api.AiStatus
import dev.shed.api.AiTab
import dev.shed.api.AiTranscript
import dev.shed.api.AiUser
import dev.shed.api.Bench
import dev.shed.api.Call
import dev.shed.api.Event
import dev.shed.api.Policy
import dev.shed.api.Reply
import dev.shed.api.Tab
import dev.shed.api.TabKind
import dev.shed.api.Topic
import dev.shed.api.WorkspaceInfo
import dev.shed.api.WorkspaceState
import dev.shed.data.ThemeChoice
import dev.shed.ui.LocalSession
import dev.shed.ui.ai.AiScreen
import dev.shed.ui.ai.AiTabActions
import dev.shed.ui.ai.AiTabData
import dev.shed.ui.ai.AiTabView
import dev.shed.ui.common.nowSeconds
import dev.shed.ui.theme.ShedTheme
import java.util.concurrent.CopyOnWriteArrayList
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * Find in an AI tab's conversation (the bar's count, next and previous
 * going round, the matches marked) and searching every conversation's text
 * from the sessions sheet: the results with their snippets marked, and a
 * snippet opening its session with find on its match.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-xxhdpi")
class FindScreens {
    @get:Rule val compose = createComposeRule()

    private val now = nowSeconds()
    private var nexus: FakeNexus? = null

    @After fun tearDown() { nexus?.close() }

    private fun user(text: String) = AiEntry.User(AiUser(text, at = (now - 600).toUInt()))
    private fun answer(text: String) = AiEntry.Assistant(AiAssistant(text))

    private fun waitFor(text: String) {
        compose.waitUntil(10_000) { compose.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes().isNotEmpty() }
    }

    /** Text nodes holding [text] with a part of them marked (a background). */
    private fun marked(text: String) = SemanticsMatcher("marked") { node ->
        node.config.getOrNull(SemanticsProperties.Text).orEmpty().any { t ->
            t.text.contains(text) && t.spanStyles.any { it.item.background != Color.Unspecified }
        }
    }

    private fun showTab(entries: List<AiEntry>) {
        compose.setContent {
            ShedTheme(ThemeChoice.Dark) {
                AiTabView(
                    AiTabData(
                        ws = "w", tab = "t", title = "Keep the logbook's query", subtitle = "shed · AI", accent = Color(0xFF5C9DFF),
                        ai = AiTab(folder = "/home/you/shed", mode = "default", activity = AiActivity.Idle),
                        entries = entries, status = AiStatus(session = "s1", state = AiActivity.Idle), limits = null,
                        info = AiInfo(emptyList(), emptyList()), pictures = emptyMap(), ended = false, canChange = true,
                        home = "/home/you", drafts = 0,
                    ),
                    AiTabActions(
                        send = {}, upload = { name, _ -> name }, loadPicture = {}, back = {}, sessions = {}, review = {}, drafts = {},
                        git = {}, copyAll = {}, userAction = { _, _, _ -> }, picture = {}, timer = {},
                    ),
                    { nowSeconds() },
                )
            }
        }
    }

    @Test fun findBarCountsAndGoesRound() {
        val entries = listOf(
            user("Where does the logbook keep its query?"),
            answer("It keeps the **query** in a plain `remember`, so a rotation drops it."),
        ) + (1..20).map { answer("Step $it: nothing to see here, moving on with the work.") }
        showTab(entries)
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Find in the conversation").performClick()
        compose.waitForIdle()
        val field = compose.onNode(hasSetTextAction() and isFocused())
        field.performTextInput("QUERY")
        // Opened at the end: no match from the top of the screen on, so the last.
        waitFor("2 of 2")
        field.performImeAction()
        waitFor("1 of 2")
        compose.waitUntil(10_000) { compose.onAllNodes(marked("Where does the logbook")).fetchSemanticsNodes().isNotEmpty() }
        compose.onNodeWithContentDescription("Previous match").performClick()
        waitFor("2 of 2")
        compose.onNodeWithContentDescription("Next match").performClick()
        waitFor("1 of 2")
        compose.waitForIdle()
        compose.onNodeWithText("Where does the logbook", substring = true).assertIsDisplayed()
        captureScreenRoboImage(screenshot("ai-find-dark"))
        // Case: none written so.
        compose.onNodeWithContentDescription("Match case").performClick()
        waitFor("No matches")
        compose.onNodeWithContentDescription("Close find").performClick()
        compose.waitForIdle()
        assertTrue(compose.onAllNodes(hasText("No matches")).fetchSemanticsNodes().isEmpty())
    }

    /** A match deep in a long answer: its entry scrolled to, then the match itself brought into view. */
    @Test fun aMatchInALongAnswerIsBroughtIntoView() {
        val long = (1..40).joinToString("\n\n") { "Paragraph $it of a long answer, nothing in it." } + "\n\nAt last the needle is here."
        showTab(listOf(user("Find it"), answer(long)) + (1..20).map { answer("Step $it: moving on.") })
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Find in the conversation").performClick()
        compose.waitForIdle()
        compose.onNode(hasSetTextAction() and isFocused()).performTextInput("needle")
        waitFor("1 of 1")
        compose.waitForIdle()
        compose.onNodeWithText("At last the needle", substring = true).assertIsDisplayed()
        compose.onNode(marked("At last the needle")).assertExists()
    }

    @Test fun searchingAllConversationsOpensAHitsSession() {
        val home = "/home/you"
        val ai = AiTab(folder = "$home/shed", session = "s1", mode = "default", activity = AiActivity.Idle)
        val state = WorkspaceState(
            host = "laptop",
            benches = listOf(Bench("b1", "shed", "blue", cwd = "$home/shed", tabs = listOf(Tab("t1", title = "AI", kind = TabKind.Ai(ai))), activeTab = "t1")),
            closed = emptyList(),
            home = home,
        )
        val snippet = "…it keeps the query in a plain remember, so a rotation drops…"
        val at = snippet.indexOf("query").toUInt()
        val found = AiFound(
            conversations = listOf(
                AiFoundConversation(
                    session = "s0b",
                    title = "Keep the logbook's query",
                    modified = (now - 7200).toUInt(),
                    parts = 2u,
                    hits = listOf(AiFoundHit("s0", "assistant", (now - 9000).toUInt(), snippet, listOf(at, at + 5u), 1u, "First the query: it keeps the query in…")),
                    more = true,
                ),
            ),
            complete = false,
            read = 40u,
            total = 55u,
        )
        val later = listOf(
            user("Where does the logbook keep its query?"),
            answer("First the query: it keeps the query in a plain `remember`, so a rotation drops the query."),
            user("Keep the query then."),
        )
        val calls = CopyOnWriteArrayList<Call>()
        val isAi: (Topic) -> Boolean = { it is Topic.Ai }
        val fake = FakeNexus(
            WorkspaceInfo("w1", "laptop", true, now.toUInt(), Policy.Full, "0.9.0"),
            state,
            answer = { call ->
                calls.add(call)
                when (call) {
                    is Call.AiSessions -> Reply.Sessions(
                        listOf(
                            AiSession("s1", "Say hello", (now - 60).toUInt(), prompts = 1u),
                            AiSession("s0b", "Keep the logbook's query", (now - 7200).toUInt(), prompts = 2u),
                        ),
                    )
                    is Call.AiSearch -> Reply.AiFound(found)
                    is Call.AiOpenSession -> {
                        nexus?.push(Event.AiTranscript(AiTranscript(0u, later, AiStatus(session = call.content.session, state = AiActivity.Idle))), isAi)
                        Reply.Done
                    }
                    else -> Reply.Done
                }
            },
            events = { topic ->
                if (topic is Topic.Ai) {
                    listOf(Event.AiTranscript(AiTranscript(0u, listOf(user("Hello"), answer("Hi! What shall we do?")), AiStatus(session = "s1", state = AiActivity.Idle))))
                } else {
                    emptyList()
                }
            },
        )
        nexus = fake
        compose.setContent {
            CompositionLocalProvider(LocalSession provides fake.session) {
                ShedTheme(ThemeChoice.Dark) { AiScreen(rememberNavController(), "w1", "t1") }
            }
        }
        waitFor("What shall we do")
        compose.onNodeWithContentDescription("Sessions").performClick()
        waitFor("Say hello")
        compose.onNodeWithContentDescription("Search the conversations' text").performClick()
        val field = compose.onNode(hasSetTextAction() and hasText("Search the conversations"))
        field.performTextInput("query")
        waitFor("Stopped after 40 of 55 conversations")
        compose.onNodeWithText("2 parts", substring = true).assertExists()
        compose.onNodeWithText("more matches").assertExists()
        compose.onNodeWithText("Claude").assertExists()
        compose.onNode(marked("rotation drops")).assertExists()
        assertTrue(calls.any { it is Call.AiSearch && it.content.query == "query" && it.content.tab == "t1" })
        compose.waitForIdle()
        captureScreenRoboImage(screenshot("ai-search-dark"))
        compose.onNodeWithText(snippet).performClick()
        compose.waitUntil(10_000) { calls.any { it is Call.AiOpenSession } }
        assertTrue(calls.contains(Call.AiOpenSession(AiOpenSession("t1", "s0"))))
        // The session shown, find opens on the hit's match: the answer's second (the third of five).
        waitFor("3 of 5")
        compose.waitUntil(10_000) { compose.onAllNodes(marked("First the query")).fetchSemanticsNodes().isNotEmpty() }
    }
}
