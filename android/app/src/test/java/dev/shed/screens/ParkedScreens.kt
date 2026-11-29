package dev.shed.screens

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.navigation.compose.rememberNavController
import com.github.takahirom.roborazzi.captureScreenRoboImage
import dev.shed.api.Bench
import dev.shed.api.ClosedBench
import dev.shed.api.Pane
import dev.shed.api.Policy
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
 * Parked benches in the workspaces list: their mark, and "Hide parked
 * benches" leaving out the closed ones (running ones stay), kept in the
 * app's settings.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-xxhdpi")
class ParkedScreens {
    @get:Rule val compose = createComposeRule()

    private val now = nowSeconds()
    private val home = "/home/you"
    private val shell = Tab("t1", title = "shell", kind = TabKind.Terminal, panes = listOf(Pane("p1", "$home/shed", 80u, 24u)), activePane = "p1")
    private val state = WorkspaceState(
        host = "laptop",
        benches = listOf(
            Bench("b1", "shed", "blue", cwd = "$home/shed", tabs = listOf(shell), activeTab = "t1"),
            Bench("b2", "notes", "green", cwd = "$home/notes", tabs = listOf(shell.copy(id = "t2")), activeTab = "t2", shown = false, parked = true),
        ),
        closed = listOf(
            ClosedBench("website", "coral", cwd = "$home/site", tabs = emptyList(), saved = (now - 86_400).toUInt()),
            ClosedBench("old-blog", "brown", cwd = "$home/blog", tabs = emptyList(), saved = (now - 30 * 86_400).toUInt(), parked = true),
        ),
        home = home,
    )
    private val settings = Settings(RuntimeEnvironment.getApplication())
    private var nexus: FakeNexus? = null

    @After fun tearDown() { nexus?.close() }

    private fun show(hideParked: Boolean) {
        settings.hideParked = hideParked
        val fake = FakeNexus(WorkspaceInfo("w1", "laptop", true, now.toUInt(), Policy.Full, "0.9.0"), state)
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

    @Test fun parkedAreMarked() {
        show(hideParked = false)
        waitFor("2 closed benches")
        compose.onNodeWithText("2 closed benches").performClick()
        waitFor("old-blog")
        // The running parked bench and the closed one, each with its mark.
        assertEquals(2, count("Parked"))
        compose.waitForIdle()
        captureScreenRoboImage(screenshot("workspaces-parked-dark"))
    }

    @Test fun hideParkedLeavesOutClosedOnes() {
        show(hideParked = true)
        waitFor("1 parked bench hidden")
        compose.onNodeWithText("1 closed bench").performClick()
        waitFor("website")
        assertEquals(0, count("old-blog"))
        // Running, so still listed, with its mark.
        assertEquals(1, count("notes", substring = false))
        assertEquals(1, count("Parked"))
        compose.waitForIdle()
        captureScreenRoboImage(screenshot("workspaces-hide-parked-dark"))
    }

    @Test fun theToggleIsKept() {
        show(hideParked = false)
        waitFor("2 closed benches")
        compose.onNodeWithContentDescription("Hide parked benches").performClick()
        waitFor("1 parked bench hidden")
        assertEquals(true, settings.hideParked)
        compose.onNodeWithContentDescription("Hide parked benches").performClick()
        waitFor("2 closed benches")
        assertEquals(false, settings.hideParked)
    }
}
