package dev.shed

import dev.shed.api.AiActivity
import dev.shed.api.AiInfo
import dev.shed.api.AiModel
import dev.shed.api.AiSettings
import dev.shed.api.AiTab
import dev.shed.ui.ai.FULL_AUTO
import dev.shed.ui.ai.ModePick
import dev.shed.ui.ai.pickMode
import dev.shed.ui.ai.pickModel
import dev.shed.ui.ai.settingsChoices
import dev.shed.ui.ai.withFolder
import dev.shed.ui.ai.asksOverLimit
import dev.shed.ui.ai.forced
import dev.shed.ui.ai.pickSpend
import dev.shed.ui.ai.spendChoices
import dev.shed.ui.ai.pickResumeAgents
import dev.shed.ui.ai.shortened
import dev.shed.ui.ai.stoppedAgents
import dev.shed.ui.ai.fenceChoices
import dev.shed.ui.ai.grantCall
import dev.shed.ui.ai.grantMinutesLeft
import dev.shed.ui.ai.revokeCall
import dev.shed.api.AiGrant
import dev.shed.api.AiGrantAccess
import dev.shed.api.AiRevokeAccess
import dev.shed.api.AiStoppedAgent
import dev.shed.api.AiSend
import dev.shed.api.AiSpend
import dev.shed.api.Call
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The AI tab's settings sheet: what it offers and what each choice changes. */
class AiSettingsTest {
    private val info = AiInfo(
        commands = emptyList(),
        models = listOf(
            AiModel("default", "Default", "Opus 5.5 · Best for everyday work", listOf("low", "medium", "high")),
            AiModel("sonnet", "Sonnet", "For quick work"),
        ),
    )

    private fun tab(model: String? = null, mode: String = "auto", effort: String? = null, follow: Boolean? = null, dirs: List<String>? = null) =
        AiTab(folder = "/home/you/shed", addDirs = dirs, model = model, mode = mode, effort = effort, activity = AiActivity.Idle, follow = follow)

    @Test
    fun noModelIsTheDefaultOne() {
        val c = settingsChoices(tab(), info)
        assertEquals(listOf(true, false), c.models.map { it.selected })
        assertEquals("Opus 5.5 · Best for everyday work", c.models[0].detail)
        assertNull(c.models[1].detail?.takeIf { it.isBlank() })
    }

    @Test
    fun effortsAreTheModelsWithItsOwnFirst() {
        val c = settingsChoices(tab(effort = "high"), info)
        assertEquals(listOf("", "low", "medium", "high"), c.efforts.map { it.value })
        assertEquals(listOf(false, false, false, true), c.efforts.map { it.selected })
        assertTrue(settingsChoices(tab(), info).efforts.first().selected)
        // A model without efforts: none to choose.
        assertTrue(settingsChoices(tab(model = "sonnet"), info).efforts.isEmpty())
    }

    @Test
    fun modes() {
        val c = settingsChoices(tab(mode = "plan"), info)
        assertEquals(listOf("default", "acceptEdits", "auto", "plan", FULL_AUTO), c.modes.map { it.value })
        assertEquals("plan", c.modes.single { it.selected }.value)
        // A mode this version does not know shows as the workspace says it.
        val newer = settingsChoices(tab(mode = "dontAsk"), info)
        assertEquals("dontAsk", newer.modes.last().name)
        assertTrue(newer.modes.last().selected)
    }

    @Test
    fun fullAutoAsksFirst() {
        assertEquals(ModePick.AskFirst, pickMode("t", "auto", FULL_AUTO))
        assertEquals(ModePick.Same, pickMode("t", "auto", "auto"))
        assertEquals(ModePick.Change(AiSettings("t", mode = "plan")), pickMode("t", "auto", "plan"))
        // Leaving Full Auto does not ask.
        assertEquals(ModePick.Change(AiSettings("t", mode = "default")), pickMode("t", FULL_AUTO, "default"))
    }

    @Test
    fun theDefaultModelIsSentAsEmpty() {
        assertEquals(AiSettings("t", model = ""), pickModel("t", "default"))
        assertEquals(AiSettings("t", model = "sonnet"), pickModel("t", "sonnet"))
    }

    @Test
    fun switchesAndFolders() {
        val c = settingsChoices(tab(follow = true, dirs = listOf("/srv/data")), info)
        assertTrue(c.follow)
        assertFalse(c.browser)
        assertEquals(listOf("/srv/data"), c.folders)
        assertEquals(listOf("/srv/data", "/srv/more"), withFolder(c.folders, "/srv/more"))
        // Once only, with or without a trailing slash.
        assertEquals(listOf("/srv/data"), withFolder(c.folders, "/srv/data/"))
        assertEquals(listOf("/srv/data"), withFolder(c.folders, " "))
    }

    @Test
    fun theSpendingStopsRows() {
        val own = tab().copy(spend = AiSpend(80u, null, "week"), spendOwn = true)
        val c = spendChoices(own)
        assertEquals("80", c.fiveHour.single { it.selected }.value)
        assertEquals("0", c.week.single { it.selected }.value)
        assertEquals("week", c.pace.single { it.selected }.value)
        assertTrue(c.own)
        // shed.toml's 85 %, which the sheet does not offer, shows too.
        assertTrue(spendChoices(tab().copy(spend = AiSpend(85u, null, "off"))).fiveHour.any { it.value == "85" && it.selected })
        assertEquals("off", spendChoices(tab()).pace.single { it.selected }.value)
        // A row changed, the rest kept.
        assertEquals(AiSpend(80u, null, "both"), pickSpend("t", own, "pace", "both").spend)
        assertEquals(AiSpend(null, null, "week"), pickSpend("t", own, "fiveHour", "0").spend)
        assertEquals(AiSpend(70u, null, "off"), pickSpend("t", tab(), "fiveHour", "70").spend)
    }

    @Test
    fun overTheStopSendingAsksFirst() {
        val held = tab().copy(held = "5-hour usage reached 82 % (your limit: 80 %)")
        assertTrue(asksOverLimit(held))
        assertFalse(asksOverLimit(held.copy(activity = AiActivity.Working)))
        assertFalse(asksOverLimit(tab()))
        val sent = forced(Call.AiSend(AiSend("t", "go on")))
        assertEquals(true, (sent as Call.AiSend).content.force)
    }

    @Test
    fun resumingStoppedAgentsIsASwitch() {
        assertTrue(spendChoices(tab().copy(resumeAgents = true)).resumeAgents)
        assertFalse(spendChoices(tab().copy(resumeAgents = false)).resumeAgents)
        // A workspace that does not say: off.
        assertFalse(spendChoices(tab()).resumeAgents)
        assertEquals(AiSettings("t", resumeAgents = false), pickResumeAgents("t", false))
        assertEquals(AiSettings("t", resumeAgents = true), pickResumeAgents("t", true))
    }

    @Test
    fun stoppedAgentsWhileHeldAndAfter() {
        val agents = listOf(AiStoppedAgent("Review the parser", "general-purpose"), AiStoppedAgent("Find callers"))
        assertNull(stoppedAgents(tab()))
        assertNull(stoppedAgents(tab().copy(stoppedAgents = emptyList(), held = "over")))

        // While the stop holds: a line of its strip, no strip of their own, no Resume Agents.
        val held = stoppedAgents(tab().copy(stoppedAgents = agents, held = "over", resumeAgents = false))!!
        assertEquals(2, held.count)
        assertEquals("“Review the parser”, “Find callers”", held.names)
        assertFalse(held.strip)
        assertFalse(held.offersResume)

        // Let go, not by themselves: the strip offers Resume Agents and Dismiss.
        val offered = stoppedAgents(tab().copy(stoppedAgents = agents, resumeAgents = false))!!
        assertTrue(offered.strip)
        assertTrue(offered.offersResume)

        // Let go, by themselves: the strip says so, only Dismiss.
        val auto = stoppedAgents(tab().copy(stoppedAgents = agents, resumeAgents = true))!!
        assertTrue(auto.strip)
        assertTrue(auto.resumes)
        assertFalse(auto.offersResume)
    }

    @Test
    fun longDescriptionsAreShortened() {
        assertEquals("Find callers", shortened("Find\n  callers "))
        val long = "Review every parser in the workspace for the cases the new grammar misses and fix them"
        val short = shortened(long)
        assertTrue(short, short.length <= 61)
        assertTrue(short.endsWith("…"))
        // Cut at a word.
        assertEquals("Review every parser in the workspace for the cases the new…", short)
        // No space near the end: cut where it is.
        assertEquals("a".repeat(60) + "…", shortened("a".repeat(80)))
    }

    @Test
    fun theFenceAndGrantsBeyondIt() {
        val now = 1_800_000_000L
        val grants = listOf(
            AiGrant("/home/you/other", write = false, until = (now + 1805).toUInt()),
            AiGrant("/home/you/old", write = true, until = (now - 1).toUInt()),
            AiGrant("/home/you/more", write = true, thisSession = true),
        )
        // Fenced: the grants in force (one whose time is up is not shown).
        val on = fenceChoices(tab().copy(fence = true, sandbox = true, grants = grants), now)
        assertTrue(on.on && on.sandboxed && !on.own)
        assertEquals(listOf("/home/you/other", "/home/you/more"), on.grants.map { it.path })
        assertEquals(30L, grantMinutesLeft(grants[0], now))
        assertNull(grantMinutesLeft(grants[2], now))
        // Not fenced (the tab's own setting): nothing to show.
        val off = fenceChoices(tab().copy(fence = false, fenceOwn = true, grants = grants), now)
        assertFalse(off.on)
        assertTrue(off.own && off.grants.isEmpty())
        // Granting: read and write for 4 hours; read only for the conversation; until taken back.
        assertEquals(Call.AiGrantAccess(AiGrantAccess("t", "~/other", true, 240u, null)), grantCall("t", " ~/other ", true, 2))
        assertEquals(Call.AiGrantAccess(AiGrantAccess("t", "~", false, null, true)), grantCall("t", "~", false, 3))
        assertEquals(Call.AiGrantAccess(AiGrantAccess("t", "/x", false, null, false)), grantCall("t", "/x", false, 4))
        assertEquals(Call.AiRevokeAccess(AiRevokeAccess("t", "/x")), revokeCall("t", "/x"))
    }
}
