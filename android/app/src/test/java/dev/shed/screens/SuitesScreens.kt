package dev.shed.screens

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isSelected
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.navigation.compose.rememberNavController
import com.github.takahirom.roborazzi.captureScreenRoboImage
import dev.shed.api.Bench
import dev.shed.api.Call
import dev.shed.api.ClosedBench
import dev.shed.api.Pane
import dev.shed.api.Policy
import dev.shed.api.Reply
import dev.shed.api.Suite
import dev.shed.api.SwitchSuite
import dev.shed.api.Tab
import dev.shed.api.TabKind
import dev.shed.api.WorkspaceInfo
import dev.shed.api.WorkspaceState
import dev.shed.data.Settings
import dev.shed.data.ThemeChoice
import dev.shed.ui.LocalSession
import dev.shed.ui.common.nowSeconds
import dev.shed.ui.theme.ShedTheme
import dev.shed.ui.workspaces.WorkspacesScreen
import java.util.concurrent.CopyOnWriteArrayList
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * Suites in the workspaces list: the switcher (All Benches and each suite,
 * the current one ticked), asking before a switch closes running benches,
 * and "This suite only" leaving out closed benches outside the current
 * suite (running ones stay), kept in the app's settings.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-xxhdpi")
class SuitesScreens {
    @get:Rule val compose = createComposeRule()

    private val now = nowSeconds()
    private val home = "/home/you"
    private val shell = Tab("t1", title = "shell", kind = TabKind.Terminal, panes = listOf(Pane("p1", "$home/api", 80u, 24u)), activePane = "p1")
    private fun bench(id: String, name: String, color: String) =
        Bench(id, name, color, cwd = "$home/$name", tabs = listOf(shell.copy(id = "t$id")), activeTab = "t$id")

    private val state = WorkspaceState(
        host = "laptop",
        benches = listOf(bench("b1", "api", "blue"), bench("b2", "web", "green"), bench("b3", "docs", "violet")),
        closed = listOf(
            ClosedBench("schema", "coral", cwd = "$home/schema", tabs = emptyList(), saved = (now - 86_400).toUInt()),
            ClosedBench("design", "brown", cwd = "$home/design", tabs = emptyList(), saved = (now - 3 * 86_400).toUInt()),
        ),
        home = home,
        suites = listOf(
            Suite("backend", listOf("api", "docs", "schema")),
            Suite("frontend", listOf("web", "design")),
            Suite("everything", listOf("api", "web", "docs", "schema", "design")),
        ),
        suite = "backend",
    )
    private val settings = Settings(RuntimeEnvironment.getApplication())
    private val calls = CopyOnWriteArrayList<Call>()
    private var nexus: FakeNexus? = null

    @After fun tearDown() { nexus?.close() }

    private fun show(state: WorkspaceState = this.state, policy: Policy = Policy.Full, suiteOnly: Boolean = false) {
        settings.hideParked = false
        settings.suiteOnly = suiteOnly
        val fake = FakeNexus(WorkspaceInfo("w1", "laptop", true, now.toUInt(), policy, "0.9.0"), state, answer = { calls.add(it); Reply.Done })
        nexus = fake
        compose.setContent {
            CompositionLocalProvider(LocalSession provides fake.session) {
                ShedTheme(ThemeChoice.Dark) { WorkspacesScreen(rememberNavController()) }
            }
        }
    }

    private fun waitFor(text: String) {
        compose.waitUntil(10_000) { compose.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes().isNotEmpty() }
    }

    private fun count(text: String, substring: Boolean = true) = compose.onAllNodes(hasText(text, substring)).fetchSemanticsNodes().size

    private fun toggles() = compose.onAllNodes(hasContentDescription("This suite only")).fetchSemanticsNodes().size

    private fun sent(): Call {
        compose.waitUntil(10_000) { calls.isNotEmpty() }
        return calls.single()
    }

    @Test fun listsSuitesAndMarksTheCurrent() {
        show()
        waitFor("All Benches")
        for (name in listOf("frontend", "backend", "everything")) assertEquals(1, count(name, substring = false))
        assertEquals(1, compose.onAllNodes(hasText("backend") and isSelected()).fetchSemanticsNodes().size)
        assertEquals(0, compose.onAllNodes(hasText("All Benches") and isSelected()).fetchSemanticsNodes().size)
        compose.waitForIdle()
        captureScreenRoboImage(screenshot("workspaces-suites-dark"))
    }

    @Test fun asksBeforeClosingAndNamesTheBenches() {
        show()
        waitFor("frontend")
        compose.onNodeWithText("frontend").performClick()
        waitFor("Close 2 benches: api and docs?")
        compose.onNodeWithText("Each is saved", substring = true).assertExists()
        compose.waitForIdle()
        captureScreenRoboImage(screenshot("workspaces-suite-switch-dark"))
        assertEquals(0, calls.size)
        compose.onNodeWithText("Close 2 Benches and Switch").performClick()
        assertEquals(Call.SwitchSuite(SwitchSuite("frontend")), sent())
    }

    @Test fun cancellingSendsNothing() {
        show()
        waitFor("frontend")
        compose.onNodeWithText("frontend").performClick()
        waitFor("Close 2 Benches and Switch")
        compose.onNodeWithText("Cancel").performClick()
        compose.waitForIdle()
        assertEquals(0, count("Close 2 Benches and Switch"))
        assertEquals(0, calls.size)
    }

    @Test fun switchesAtOnceWhenNothingCloses() {
        show()
        waitFor("everything")
        compose.onNodeWithText("everything").performClick()
        assertEquals(Call.SwitchSuite(SwitchSuite("everything")), sent())
        assertEquals(0, count("and Switch"))
    }

    @Test fun allBenchesClosesNothing() {
        show()
        waitFor("All Benches")
        compose.onNodeWithText("All Benches").performClick()
        assertEquals(Call.SwitchSuite(SwitchSuite(null)), sent())
        assertEquals(0, count("and Switch"))
    }

    @Test fun viewOnlyShowsTheSuiteButOffersNoSwitch() {
        show(policy = Policy.View)
        waitFor("View only")
        waitFor("backend")
        assertEquals(0, count("All Benches"))
        assertEquals(0, count("frontend"))
    }

    @Test fun thisSuiteOnlyLeavesOutClosedBenchesOutsideIt() {
        show(suiteOnly = true)
        waitFor("1 bench outside the suite hidden")
        compose.onNodeWithText("1 closed bench").performClick()
        waitFor("schema")
        assertEquals(0, count("design"))
        // Running, so still listed though outside the suite.
        assertEquals(1, count("web", substring = false))
        compose.waitForIdle()
        captureScreenRoboImage(screenshot("workspaces-suite-only-dark"))
    }

    @Test fun theSuiteOnlyToggleIsKept() {
        show()
        waitFor("2 closed benches")
        compose.waitUntil(10_000) { toggles() == 1 }
        compose.onNodeWithContentDescription("This suite only").performClick()
        waitFor("1 bench outside the suite hidden")
        assertEquals(true, settings.suiteOnly)
        compose.onNodeWithContentDescription("This suite only").performClick()
        waitFor("2 closed benches")
        assertEquals(false, settings.suiteOnly)
    }

    @Test fun theToggleIsOfferedOnlyInASuite() {
        show(state.copy(suite = null), suiteOnly = true)
        waitFor("All Benches")
        // Nothing left out without a current suite, the setting on or not.
        waitFor("2 closed benches")
        compose.waitForIdle()
        assertEquals(0, toggles())
        assertEquals(0, count("outside the suite"))
    }
}
