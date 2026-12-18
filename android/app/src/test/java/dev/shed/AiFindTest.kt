package dev.shed

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import dev.shed.api.AiAssistant
import dev.shed.api.AiEntry
import dev.shed.api.AiNote
import dev.shed.api.AiNotice
import dev.shed.api.AiRun
import dev.shed.api.AiRunState
import dev.shed.api.AiText
import dev.shed.api.AiTool
import dev.shed.api.AiUser
import dev.shed.ui.ai.FIND_CURRENT
import dev.shed.ui.ai.FindMarks
import dev.shed.ui.ai.FindMatch
import dev.shed.ui.ai.FindRequest
import dev.shed.ui.ai.FindState
import dev.shed.ui.ai.FindTarget
import dev.shed.ui.ai.Markdown
import dev.shed.ui.ai.MdBlock
import dev.shed.ui.ai.findMatches
import dev.shed.ui.ai.findText
import dev.shed.ui.ai.hitEntry
import dev.shed.ui.ai.markBlocks
import dev.shed.ui.ai.markText
import dev.shed.ui.ai.nextMatch
import dev.shed.ui.ai.occurrences
import dev.shed.ui.ai.previousMatch
import dev.shed.ui.ai.startAt
import dev.shed.ui.ai.targetMatch
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Find in the conversation: what is searched, matches in order, the current one, a search-all hit's place, the marks. */
class AiFindTest {
    private fun user(text: String) = AiEntry.User(AiUser(text))
    private fun answer(text: String) = AiEntry.Assistant(AiAssistant(text))
    private fun tool(summary: String, name: String = "Bash", detail: String? = null, result: String? = null) =
        AiEntry.Tool(AiTool("t-$summary", name, summary, detail = detail, result = result))

    private val all = SpanStyle(background = Color.Yellow)
    private val now = SpanStyle(background = Color.Red)

    private val entries = listOf(
        user("Fix the logbook search"), // 0
        AiEntry.Thinking(AiText("the logbook search is slow")), // 1: not searched
        tool("Grep \"search\" in app", detail = "search search", result = "search"), // 2: the title only
        answer("The **search** field drops its query.\n\n```kotlin\nval search = remember { \"\" }\n```"), // 3
        AiEntry.Note(AiNote(title = "Search compacted", detail = "search")), // 4
        AiEntry.Notice(AiNotice("Done")), // 5
        user("And SEARCH again, search"), // 6
    )

    @Test
    fun searchesWhatIsShownAsText() {
        assertEquals("Fix the logbook search", findText(entries[0]))
        assertNull(findText(entries[1]))
        assertEquals("Grep \"search\" in app", findText(entries[2]))
        assertEquals("Search compacted", findText(entries[4]))
        assertEquals("Done", findText(entries[5]))
        // A step with no summary: its name, as its line shows it; a sub-agent: its title.
        assertEquals("Read", findText(tool("", name = "Read")))
        assertEquals("look around", findText(AiEntry.Tool(AiTool("a", "Agent", "Agent: look around", run = AiRun(AiRunState.Done)))))
    }

    @Test
    fun matchesInOrderWithTheirPlaceInTheEntry() {
        val m = findMatches(entries, "search", caseSensitive = false)
        assertEquals(
            listOf(FindMatch(0, 0), FindMatch(2, 0), FindMatch(3, 0), FindMatch(3, 1), FindMatch(4, 0), FindMatch(6, 0), FindMatch(6, 1)),
            m,
        )
        assertEquals(listOf(FindMatch(0, 0), FindMatch(2, 0), FindMatch(3, 0), FindMatch(3, 1), FindMatch(6, 0)), findMatches(entries, "search", caseSensitive = true))
        assertEquals(emptyList<FindMatch>(), findMatches(entries, "", caseSensitive = false))
    }

    @Test
    fun occurrencesDoNotOverlapAndKeepTheQuerysLength() {
        assertEquals(listOf(0, 2), occurrences("aaaaa", "aa", false))
        assertEquals(listOf(4), occurrences("Ein Straße", "straße", false))
        assertEquals(listOf(0, 6), occurrences("Élan, élan", "élan", false))
        assertEquals(listOf(6), occurrences("Élan, élan", "élan", true))
        assertEquals(emptyList<Int>(), occurrences("ab", "abc", false))
    }

    @Test
    fun startsAtTheFirstMatchFromTheTopElseTheLast() {
        val m = findMatches(entries, "search", caseSensitive = false)
        assertEquals(0, startAt(m, 0))
        assertEquals(2, startAt(m, 3))
        assertEquals(5, startAt(m, 5))
        assertEquals(6, startAt(m, 7)) // past every match (the list's end): the last
        assertEquals(-1, startAt(emptyList(), 0))
    }

    @Test
    fun nextAndPreviousGoRound() {
        assertEquals(1, nextMatch(0, 3))
        assertEquals(0, nextMatch(2, 3))
        assertEquals(2, previousMatch(0, 3))
        assertEquals(2, previousMatch(-1, 3))
        assertEquals(-1, nextMatch(0, 0))
    }

    @Test
    fun stateKeepsTheCurrentMatchWhileTheConversationGrows() {
        val f = FindState()
        f.openWith("search", null)
        val m = findMatches(entries, "search", false)
        f.found(entries, "search", false, "s1", m, top = 3)
        assertEquals(FindMatch(3, 0), f.currentMatch)
        assertEquals(1, f.reveal)
        f.next()
        assertEquals(FindMatch(3, 1), f.currentMatch)
        // More output: the same match stays current, nothing scrolls.
        val more = entries + answer("search once more")
        f.found(more, "search", false, "s1", findMatches(more, "search", false), top = 0)
        assertEquals(FindMatch(3, 1), f.currentMatch)
        assertEquals(2, f.reveal)
        // Round from the last to the first.
        repeat(5) { f.next() }
        assertEquals(FindMatch(0, 0), f.currentMatch)
        f.previous()
        assertEquals(FindMatch(7, 0), f.currentMatch)
        // Another query starts again from the top.
        f.found(entries, "logbook", false, "s1", findMatches(entries, "logbook", false), top = 2)
        assertEquals(FindMatch(0, 0), f.currentMatch) // none from the top on: the last (the only)
        f.close()
        assertFalse(f.open)
        assertEquals(-1, f.current)
    }

    @Test
    fun aHitIsFoundByRoleExcerptAndNth() {
        val list = listOf(
            user("Make the  search\nkeep its query"),
            answer("The search field drops its query; the search is fine otherwise."),
            user("Search again"),
            answer("The search field drops its query again"),
        )
        // White space as one space; a cut excerpt without its "…".
        assertEquals(0, hitEntry(list, "user", "Make the search keep…"))
        assertEquals(1, hitEntry(list, "assistant", "The search field drops its query;…"))
        assertEquals(3, hitEntry(list, "assistant", "The search field drops its query again"))
        assertNull(hitEntry(list, "user", "The search field"))
        val m = findMatches(list, "search", false)
        assertEquals(FindMatch(1, 1), m[targetMatch(list, m, FindTarget("assistant", "The search field drops its query;…", 1))])
        // Past its matches: its last; not found: the first match.
        assertEquals(FindMatch(1, 1), m[targetMatch(list, m, FindTarget("assistant", "The search field drops its query;…", 7))])
        assertEquals(0, targetMatch(list, m, FindTarget("user", "nowhere", 0)))
        val f = FindState()
        f.openWith("search", FindTarget("assistant", "The search field drops its query again", 0))
        f.found(list, "search", false, "s2", m, top = list.size)
        assertEquals(FindMatch(3, 0), f.currentMatch)
        assertEquals(1, f.reveal)
    }

    @Test
    fun aRequestWaitsForItsSession() {
        val r = FindRequest("s2", "q", FindTarget("user", "x", 0), from = "s1")
        assertFalse(r.ready("s1"))
        assertTrue(r.ready("s2"))
        assertTrue(r.ready("s3")) // switched, under another id
        assertTrue(FindRequest("s1", "q", FindTarget("user", "x", 0), from = "s1").ready("s1"))
    }

    @Test
    fun marksEveryMatchAndTheCurrentOne() {
        val t = markText("search, Search, SEARCH", FindMarks("search", false, 1), all, now)
        val spans = t.spanStyles.map { Triple(it.start, it.end, it.item) }
        assertEquals(listOf(Triple(0, 6, all), Triple(8, 14, now), Triple(16, 22, all)), spans)
        assertEquals(listOf(8 to 14), t.getStringAnnotations(FIND_CURRENT, 0, t.length).map { it.start to it.end })
        assertEquals(0, markText("nothing", FindMarks("search", false, 0), all, now).spanStyles.size)
    }

    @Test
    fun marksMarkdownAsDrawnAcrossBlocks() {
        val blocks = Markdown.parse("A **search** here.\n\n- search in a list\n\n```\nsearch()\n```\n\n| a | b |\n|---|---|\n| search | x |")
        val marked = markBlocks(blocks, FindMarks("search", false, 2), all, now)
        val texts = mutableListOf<AnnotatedString>()
        fun walk(bs: List<MdBlock>) {
            for (b in bs) when (b) {
                is MdBlock.Paragraph -> texts += b.text
                is MdBlock.ListBlock -> b.items.forEach(::walk)
                is MdBlock.Code -> texts += b.marked ?: AnnotatedString(b.code)
                is MdBlock.Table -> texts += b.rows.flatten()
                else -> {}
            }
        }
        walk(marked)
        val marks = texts.flatMap { t -> t.spanStyles.filter { it.item == all || it.item == now }.map { it.item } }
        // The paragraph, the list, the code block, the table cell: the third (the code) is current.
        assertEquals(listOf(all, all, now, all), marks)
        // Fewer drawn than the source has: the last drawn is current.
        val few = markBlocks(Markdown.parse("one search"), FindMarks("search", false, 5), all, now)
        assertEquals(now, (few.single() as MdBlock.Paragraph).text.spanStyles.last().item)
    }
}
