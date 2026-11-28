package dev.shed

import dev.shed.api.AiFork
import dev.shed.api.AiSession
import dev.shed.ui.ai.forksOf
import dev.shed.ui.ai.laterSessions
import org.junit.Assert.assertEquals
import org.junit.Test

class AiSessionsTest {
    private fun session(id: String, parent: String?) = AiSession(id = id, title = id, modified = 0u, prompts = 1u, parent = parent)

    @Test
    fun deletingASessionTakesThoseGoingOnFromItAlong() {
        val all = listOf(session("a", null), session("b", "a"), session("bb", "b"), session("c", "a"), session("z", null))
        assertEquals(listOf("b", "bb", "c"), laterSessions(all, "a").map { it.id }.sorted())
        assertEquals(listOf("bb"), laterSessions(all, "b").map { it.id })
        assertEquals(emptyList<String>(), laterSessions(all, "z").map { it.id })
    }

    @Test
    fun forksStayWhenTheirOriginalGoes() {
        val fork = AiSession(id = "f", title = "f", modified = 0u, prompts = 4u, fork = AiFork(of = "a", title = "a", after = 3u))
        val all = listOf(session("a", null), session("b", "a"), fork, session("fc", "f"))
        assertEquals(listOf("b"), laterSessions(all, "a").map { it.id })
        assertEquals(listOf("fc"), laterSessions(all, "f").map { it.id })
        assertEquals(1, forksOf(all, listOf("a", "b")))
        assertEquals(0, forksOf(all, listOf("a", "f")))
    }
}
