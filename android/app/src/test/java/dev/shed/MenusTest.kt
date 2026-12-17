package dev.shed

import dev.shed.api.Bench
import dev.shed.api.BenchRef
import dev.shed.api.Call
import dev.shed.api.ClosedBench
import dev.shed.api.CommandTab
import dev.shed.api.LogEntry
import dev.shed.api.NewTab
import dev.shed.api.NewTabKind
import dev.shed.api.Suite
import dev.shed.api.SwitchSuite
import dev.shed.api.WorkspaceState
import dev.shed.ui.logbook.LogMenu
import dev.shed.ui.logbook.logMenu
import dev.shed.ui.logbook.runAgain
import dev.shed.ui.logbook.runBench
import dev.shed.ui.project.FileMenu
import dev.shed.ui.project.fileMenu
import dev.shed.ui.project.fullPath
import dev.shed.ui.workspaces.BenchMenu
import dev.shed.ui.workspaces.benchMenu
import dev.shed.ui.workspaces.closedBySwitch
import dev.shed.ui.workspaces.currentSuite
import dev.shed.ui.workspaces.listedClosed
import dev.shed.ui.workspaces.namesList
import dev.shed.ui.workspaces.switchSuiteCall
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** What the long-press menus offer, and what their actions send. */
class MenusTest {
    private val entry = LogEntry("cargo test -p shed-save", "/home/you/shed", 0, 1_763_500_000u, 4.2, bench = "b1", tab = "t1")

    @Test
    fun logbookOffersRunningOnlyWithABench() {
        assertEquals(listOf(LogMenu.CopyCommand, LogMenu.CopyFolder, LogMenu.Run), logMenu(canRun = true))
        assertEquals(listOf(LogMenu.CopyCommand, LogMenu.CopyFolder), logMenu(canRun = false))
    }

    @Test
    fun runsInItsOwnBenchElseTheOneItWasOpenedFrom() {
        assertEquals("b1", runBench(entry, "b2", listOf("b1", "b2")))
        // Its bench is closed now: the one the logbook came from.
        assertEquals("b2", runBench(entry, "b2", listOf("b2")))
        assertNull(runBench(entry, null, listOf("b3")))
        assertNull(runBench(entry.copy(bench = null), "b9", listOf("b1")))
    }

    @Test
    fun runningAgainOpensACommandTabInItsFolder() {
        assertEquals(
            Call.NewTab(NewTab(BenchRef.Running("b1"), NewTabKind.Command(CommandTab("/home/you/shed", "cargo test -p shed-save")))),
            runAgain(entry, "b1"),
        )
    }

    @Test
    fun filesAndFolders() {
        assertEquals(listOf(FileMenu.Open, FileMenu.Download, FileMenu.CopyPath, FileMenu.CopyRelative), fileMenu(dir = false, expanded = false))
        assertEquals(listOf(FileMenu.Open, FileMenu.CopyPath, FileMenu.CopyRelative), fileMenu(dir = true, expanded = false))
        assertEquals(listOf(FileMenu.Fold, FileMenu.CopyPath, FileMenu.CopyRelative), fileMenu(dir = true, expanded = true))
        assertEquals("/home/you/shed/src/main.rs", fullPath("/home/you/shed", "src/main.rs"))
        assertEquals("/home/you/shed/src", fullPath("/home/you/shed/", "/src"))
        assertEquals("/home/you/shed", fullPath("/home/you/shed", ""))
    }

    @Test
    fun benches() {
        assertEquals(listOf(BenchMenu.Open, BenchMenu.Rename, BenchMenu.Park, BenchMenu.Close), benchMenu(running = true, canChange = true))
        assertEquals(listOf(BenchMenu.Open, BenchMenu.Load, BenchMenu.LoadStart, BenchMenu.Rename, BenchMenu.Park), benchMenu(running = false, canChange = true))
        // A parked bench offers Unpark instead.
        assertEquals(listOf(BenchMenu.Open, BenchMenu.Rename, BenchMenu.Unpark, BenchMenu.Close), benchMenu(running = true, canChange = true, parked = true))
        assertEquals(listOf(BenchMenu.Open, BenchMenu.Load, BenchMenu.LoadStart, BenchMenu.Rename, BenchMenu.Unpark), benchMenu(running = false, canChange = true, parked = true))
        assertEquals(listOf(BenchMenu.Open), benchMenu(running = true, canChange = false))
        assertEquals(listOf(BenchMenu.Open), benchMenu(running = false, canChange = false, parked = true))
        // Closing asks first, in red; nothing else does.
        assertEquals(listOf(BenchMenu.Close), BenchMenu.entries.filter { it.danger })
    }

    @Test
    fun hideParked() {
        val closed = listOf(
            ClosedBench("website", "coral", cwd = "/srv/site", tabs = emptyList(), saved = 0u),
            ClosedBench("old-blog", "brown", cwd = "/srv/blog", tabs = emptyList(), saved = 0u, parked = true),
        )
        assertEquals(closed, listedClosed(closed, hideParked = false))
        assertEquals(listOf("website"), listedClosed(closed, hideParked = true).map { it.name })
    }

    private fun bench(name: String, closing: Boolean? = null) =
        Bench(name, name, "blue", cwd = "/srv/$name", tabs = emptyList(), activeTab = "", closing = closing)

    private val suites = listOf(Suite("frontend", listOf("web", "design")), Suite("empty"))

    @Test
    fun thisSuiteOnly() {
        val closed = listOf(
            ClosedBench("design", "coral", cwd = "/srv/design", tabs = emptyList(), saved = 0u),
            ClosedBench("old-blog", "brown", cwd = "/srv/blog", tabs = emptyList(), saved = 0u),
            ClosedBench("web-old", "brown", cwd = "/srv/web-old", tabs = emptyList(), saved = 0u, parked = true),
        )
        assertEquals(listOf("design"), listedClosed(closed, hideParked = false, suite = suites[0]).map { it.name })
        assertEquals(emptyList<String>(), listedClosed(closed, hideParked = false, suite = suites[1]).map { it.name })
        // With no current suite the filter leaves nothing out.
        assertEquals(closed, listedClosed(closed, hideParked = false, suite = null))
        // Both filters at once.
        val parkedDesign = closed.map { if (it.name == "design") it.copy(parked = true) else it }
        assertEquals(emptyList<String>(), listedClosed(parkedDesign, hideParked = true, suite = suites[0]).map { it.name })
    }

    @Test
    fun theCurrentSuite() {
        val state = WorkspaceState("laptop", emptyList(), emptyList(), suites = suites, suite = "frontend")
        assertEquals(suites[0], state.currentSuite())
        assertNull(state.copy(suite = null).currentSuite())
        // A name it has no suite of: as All Benches.
        assertNull(state.copy(suite = "gone").currentSuite())
        assertNull(state.copy(suites = null).currentSuite())
    }

    @Test
    fun whatASwitchCloses() {
        val state = WorkspaceState(
            "laptop",
            benches = listOf(bench("api"), bench("web"), bench("docs"), bench("ops", closing = true)),
            closed = listOf(ClosedBench("design", "coral", cwd = "/srv/design", tabs = emptyList(), saved = 0u)),
            suites = suites,
        )
        // Running ones outside the suite, not those closing already.
        assertEquals(listOf("api", "docs"), closedBySwitch(state, "frontend").map { it.name })
        assertEquals(listOf("api", "web", "docs"), closedBySwitch(state, "empty").map { it.name })
        // All Benches closes nothing; nor does a suite it does not have.
        assertEquals(emptyList<Bench>(), closedBySwitch(state, null))
        assertEquals(emptyList<Bench>(), closedBySwitch(state, "gone"))
    }

    @Test
    fun switchingSuites() {
        assertEquals(Call.SwitchSuite(SwitchSuite("frontend")), switchSuiteCall("frontend"))
        assertEquals(Call.SwitchSuite(SwitchSuite(null)), switchSuiteCall(null))
        assertEquals("", namesList(emptyList()))
        assertEquals("api", namesList(listOf("api")))
        assertEquals("api and web", namesList(listOf("api", "web")))
        assertEquals("api, web and docs", namesList(listOf("api", "web", "docs")))
    }
}
