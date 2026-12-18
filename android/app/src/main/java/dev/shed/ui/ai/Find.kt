package dev.shed.ui.ai

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import dev.shed.api.AiEntry
import dev.shed.api.AiTool

// Find in the open conversation: what is searched, the matches in order,
// which one is current, and marking them in the text drawn. Pure (Compose
// state and text only), so tested on the JVM.
//
// The app has the whole conversation (the transcript from 0 carries every
// entry, and the list draws them all, lazily), so finding is done here over
// all of it: there is nothing to load first.

/** The longest query the workspace searches the conversations' text for. */
const val MAX_FIND_QUERY = 200

/** A tool step's line as drawn: a sub-agent's or background task's title, else its summary (its name when that is empty). */
fun toolTitle(tool: AiTool): String = if (tool.run != null) runTitle(tool) else tool.summary.ifEmpty { tool.name }

/**
 * The text find looks in, per entry: your messages and Claude's answers
 * (the Markdown as written, code blocks too), a tool step's title line, a
 * note's title, a notice. Not thinking, tool input or output, permission
 * cards. A tool step's details and a note's are folded away; only their
 * title lines (always shown) are searched, so a match never needs anything
 * opened.
 */
fun findText(entry: AiEntry): String? = when (entry) {
    is AiEntry.User -> entry.content.text
    is AiEntry.Assistant -> entry.content.text
    is AiEntry.Tool -> toolTitle(entry.content)
    is AiEntry.Note -> entry.content.title
    is AiEntry.Notice -> entry.content.text
    else -> null
}

/**
 * Where [query] is in [text], in order, not overlapping: start positions
 * (each match is `query.length` long). Case aside unless [caseSensitive]:
 * compared character by character, so a match is as long as the query even
 * where lowercasing would change a length.
 */
fun occurrences(text: String, query: String, caseSensitive: Boolean): List<Int> {
    if (query.isEmpty() || query.length > text.length) return emptyList()
    val out = ArrayList<Int>()
    if (caseSensitive) {
        var at = text.indexOf(query)
        while (at >= 0) {
            out += at
            at = text.indexOf(query, at + query.length)
        }
        return out
    }
    val last = text.length - query.length
    var i = 0
    while (i <= last) {
        if (text.regionMatches(i, query, 0, query.length, ignoreCase = true)) {
            out += i
            i += query.length
        } else {
            i++
        }
    }
    return out
}

/** A match: the [k]-th (from 0) in the searched text of the entry at [entry]. */
data class FindMatch(val entry: Int, val k: Int)

/** Every match in the conversation, in order. */
fun findMatches(entries: List<AiEntry>, query: String, caseSensitive: Boolean): List<FindMatch> {
    if (query.isEmpty()) return emptyList()
    val out = ArrayList<FindMatch>()
    entries.forEachIndexed { i, e ->
        val text = findText(e) ?: return@forEachIndexed
        val n = occurrences(text, query, caseSensitive).size
        for (k in 0 until n) out += FindMatch(i, k)
    }
    return out
}

/** The match to start at: the first at or after the entry at the top of the list ([top]), else the last. -1: none. */
fun startAt(matches: List<FindMatch>, top: Int): Int {
    if (matches.isEmpty()) return -1
    val i = matches.indexOfFirst { it.entry >= top }
    return if (i >= 0) i else matches.size - 1
}

/** The next match after [current], round to the first. */
fun nextMatch(current: Int, count: Int): Int = if (count == 0) -1 else (current + 1).mod(count)

/** The match before [current], round to the last (from none: the last). */
fun previousMatch(current: Int, count: Int): Int = if (count == 0) -1 else if (current < 0) count - 1 else (current - 1).mod(count)

/** Text on one line: runs of white space as one space, trimmed. */
fun oneLine(text: String): String = text.trim().replace(Regex("\\s+"), " ")

/**
 * The message a hit of search-all is in: the first entry of its role
 * (`user`, `assistant`) whose text, on one line, holds [excerpt] (the
 * message's beginning, `…` where cut). `null`: none does.
 */
fun hitEntry(entries: List<AiEntry>, role: String, excerpt: String): Int? {
    val start = oneLine(excerpt.removeSuffix("…"))
    return entries.indices.firstOrNull { i ->
        val text = when (val e = entries[i]) {
            is AiEntry.User -> if (role == "user") e.content.text else null
            is AiEntry.Assistant -> if (role == "assistant") e.content.text else null
            else -> null
        }
        text != null && oneLine(text).contains(start)
    }
}

/** What a hit of search-all points at: its message (by role and excerpt) and which match of it. */
data class FindTarget(val role: String, val excerpt: String, val nth: Int)

/** The index (in [matches]) of [target]'s match: its message's [FindTarget.nth] match (its last, if fewer), else the first match. */
fun targetMatch(entries: List<AiEntry>, matches: List<FindMatch>, target: FindTarget): Int {
    if (matches.isEmpty()) return -1
    val entry = hitEntry(entries, target.role, target.excerpt) ?: return 0
    val inIt = matches.withIndex().filter { it.value.entry == entry }
    if (inIt.isEmpty()) return 0
    return inIt[target.nth.coerceIn(0, inIt.size - 1)].index
}

/**
 * Find's state in an AI tab: open or not, the query and case, the matches
 * and which is current, and asking the conversation to show the current one.
 */
class FindState {
    var open by mutableStateOf(false)
        private set
    var query by mutableStateOf("")
    var caseSensitive by mutableStateOf(false)
    var matches by mutableStateOf(emptyList<FindMatch>())
        private set

    /** Index in [matches]; -1: none. */
    var current by mutableIntStateOf(-1)
        private set

    /** Bumped each time the current match is to be scrolled to. */
    var reveal by mutableIntStateOf(0)
        private set

    /** Bumped by [openWith], so a search runs again for the same query. */
    var asked by mutableIntStateOf(0)
        private set

    /** Scrolled to the current match's entry: its text brings the match itself into view, once. */
    var revealPending by mutableStateOf(false)

    private var searched: Any? = null
    private var target: FindTarget? = null

    val currentMatch: FindMatch? get() = matches.getOrNull(current)

    fun show() {
        open = true
    }

    fun close() {
        open = false
        matches = emptyList()
        current = -1
        searched = null
        target = null
        revealPending = false
    }

    /** Opens with [query] (case aside), making [target]'s match current once the matches are in. */
    fun openWith(query: String, target: FindTarget?) {
        this.query = query.take(MAX_FIND_QUERY)
        caseSensitive = false
        this.target = target
        searched = null
        open = true
        asked++
    }

    /**
     * The matches for [query] in [entries] (of [session]). A new query (or
     * conversation) starts at the first match at or after the entry at the
     * top ([top]) and scrolls to it; the same one again (entries changed)
     * keeps the current match where it still is, without scrolling.
     */
    fun found(entries: List<AiEntry>, query: String, caseSensitive: Boolean, session: String?, found: List<FindMatch>, top: Int) {
        val key = Triple(query, caseSensitive, session)
        val fresh = searched != key
        val old = currentMatch
        searched = key
        matches = found
        val t = target
        target = null
        current = when {
            t != null -> targetMatch(entries, found, t)
            fresh -> startAt(found, top)
            else -> found.indexOf(old).takeIf { it >= 0 } ?: startAt(found, top)
        }
        if ((fresh || t != null) && current >= 0) reveal++
    }

    fun next() {
        if (matches.isEmpty()) return
        current = nextMatch(current, matches.size)
        reveal++
    }

    fun previous() {
        if (matches.isEmpty()) return
        current = previousMatch(current, matches.size)
        reveal++
    }
}

/** What an entry marks: [query]'s matches, the [current]-th of them (from 0) as the current one (-1: none). */
data class FindMarks(val query: String, val caseSensitive: Boolean, val current: Int)

/** The annotation on the current match's text (to bring it into view). */
const val FIND_CURRENT = "find-current"

/**
 * Marks matches in text drawn, counting them across calls (an answer's
 * blocks in the order drawn): all with [all], the [current]-th with [now].
 */
class Marker(private val query: String, private val caseSensitive: Boolean, private val current: Int, private val all: SpanStyle, private val now: SpanStyle) {
    /** Matches marked so far. */
    var seen = 0
        private set

    fun mark(text: AnnotatedString): AnnotatedString {
        val starts = occurrences(text.text, query, caseSensitive)
        if (starts.isEmpty()) return text
        val b = AnnotatedString.Builder(text)
        for ((i, s) in starts.withIndex()) {
            val end = s + query.length
            if (seen + i == current) {
                b.addStyle(now, s, end)
                b.addStringAnnotation(FIND_CURRENT, "", s, end)
            } else {
                b.addStyle(all, s, end)
            }
        }
        seen += starts.size
        return b.toAnnotatedString()
    }

    fun mark(text: String): AnnotatedString = mark(AnnotatedString(text))
}

/** [text] with [marks]' matches marked. */
fun markText(text: String, marks: FindMarks, all: SpanStyle, now: SpanStyle): AnnotatedString =
    Marker(marks.query, marks.caseSensitive, marks.current, all, now).mark(text)

/**
 * Markdown blocks with [marks]' matches marked in their text as drawn
 * (paragraphs, headings, lists, quotes, code blocks, tables, footnotes).
 * The text drawn is not the source searched (no `**`, links as their
 * words), so the current match is the [FindMarks.current]-th found in what
 * is drawn, the last one if there are fewer.
 */
fun markBlocks(blocks: List<MdBlock>, marks: FindMarks, all: SpanStyle, now: SpanStyle): List<MdBlock> {
    val counter = Marker(marks.query, marks.caseSensitive, -1, all, now)
    walkBlocks(blocks, counter)
    if (counter.seen == 0) return blocks
    val current = if (marks.current < 0) -1 else marks.current.coerceAtMost(counter.seen - 1)
    return walkBlocks(blocks, Marker(marks.query, marks.caseSensitive, current, all, now))
}

private fun walkBlocks(blocks: List<MdBlock>, m: Marker): List<MdBlock> = blocks.map { b ->
    when (b) {
        is MdBlock.Paragraph -> b.copy(text = m.mark(b.text))
        is MdBlock.Heading -> b.copy(text = m.mark(b.text))
        is MdBlock.Code -> m.mark(b.code).let { if (it.spanStyles.isEmpty()) b else b.copy(marked = it) }
        is MdBlock.Quote -> b.copy(blocks = walkBlocks(b.blocks, m))
        is MdBlock.ListBlock -> b.copy(items = b.items.map { walkBlocks(it, m) })
        is MdBlock.Table -> b.copy(header = b.header.map(m::mark), rows = b.rows.map { row -> row.map(m::mark) })
        is MdBlock.Footnotes -> b.copy(items = b.items.map { it.copy(text = m.mark(it.text)) })
        else -> b
    }
}

/**
 * A hit of search-all to show: its session opened, then find opened with
 * [query] at [target]'s match. [from]: the session shown when it was asked.
 */
data class FindRequest(val session: String, val query: String, val target: FindTarget, val from: String? = null) {
    /**
     * Whether the conversation shown ([shown]) is the hit's: its session,
     * or another than before (the switch happened, the id it got aside).
     */
    fun ready(shown: String?): Boolean = shown == session || shown != from
}
