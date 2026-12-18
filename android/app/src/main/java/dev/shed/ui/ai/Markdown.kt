package dev.shed.ui.ai

import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.style.BaselineShift
import androidx.compose.ui.unit.em
import dev.shed.api.MarkdownPictureKind

/** Markdown as blocks to lay out natively. */
sealed interface MdBlock {
    data class Paragraph(val text: AnnotatedString) : MdBlock
    /** [anchor]: GitHub's for it (files only). */
    data class Heading(val level: Int, val text: AnnotatedString, val anchor: String = "") : MdBlock
    /** [marked]: the code with find's matches marked (an AI tab's answers only). */
    data class Code(val lang: String, val code: String, val marked: AnnotatedString? = null) : MdBlock
    /** [alert]: GitHub's `> [!NOTE]` and the like (files only). */
    data class Quote(val blocks: List<MdBlock>, val alert: MdAlert? = null) : MdBlock
    /** [tasks]: per item, a task's state or null (files only; empty: none). */
    data class ListBlock(val ordered: Boolean, val start: Int, val items: List<List<MdBlock>>, val tasks: List<Boolean?> = emptyList()) : MdBlock
    /** [align]: per column (files only; empty: all to the start). */
    data class Table(val header: List<AnnotatedString>, val rows: List<List<AnnotatedString>>, val align: List<MdAlign> = emptyList()) : MdBlock
    data object Rule : MdBlock

    // Markdown files only (`Markdown.parseDoc`):

    /** A picture of the project's: [path] from its folder (null: outside it, or not a picture). */
    data class Image(val path: String?, val url: String, val alt: String, val link: String?) : MdBlock
    /** A diagram, drawn by the workspace. */
    data class Diagram(val kind: MarkdownPictureKind, val source: String) : MdBlock
    /** Math on a line of its own, as TeX, drawn by the workspace. */
    data class Math(val tex: String) : MdBlock
    /** The footnotes referred to, at the end. */
    data class Footnotes(val items: List<MdFootnote>) : MdBlock
}

data class MdFootnote(val number: Int, val label: String, val text: AnnotatedString) {
    val anchor: String get() = "fn-$label"
}

enum class MdAlert { Note, Tip, Important, Warning, Caution }

enum class MdAlign { Start, Left, Center, Right }

/** How inline code, links, math and footnote numbers look. */
data class MdStyle(
    val code: SpanStyle = SpanStyle(fontFamily = FontFamily.Monospace),
    val link: SpanStyle = SpanStyle(textDecoration = TextDecoration.Underline),
    val math: SpanStyle = SpanStyle(fontFamily = FontFamily.Monospace, fontStyle = FontStyle.Italic),
    val sup: SpanStyle = SpanStyle(baselineShift = BaselineShift.Superscript, fontSize = 0.75.em),
)

/**
 * A Markdown file being read: where it is (links and pictures are relative
 * to it), its footnotes' texts, and the order they are referred to.
 */
private class DocRead(val from: String, val defs: Map<String, String>) {
    val referred = ArrayList<String>()
    /** Where the text of the paragraph being made last broke a line (HTML's `<br>`, `<p>`). */
    var brokeAt = -1
    /** Inside a link: pictures' words go where it goes. */
    var inLink = 0
}

/** Link targets in a file's text: the web's as they are, `#anchor`, or a project's file. */
object MdLinks {
    const val FILE = "shed-file:"

    /** Where a link written in file [from] goes, or null if it is not one to follow. */
    fun resolve(href: String, from: String): String? {
        val h = href.trim()
        if (Regex("^(https?://|mailto:)", RegexOption.IGNORE_CASE).containsMatchIn(h)) return h
        if (h.startsWith("#")) return if (h.length > 1) "#" + decode(h.drop(1)) else null
        if (Regex("^[a-z][a-z0-9+.-]*:", RegexOption.IGNORE_CASE).containsMatchIn(h) || h.startsWith("//")) return null
        val hash = h.indexOf('#')
        val anchor = if (hash < 0) null else decode(h.substring(hash + 1)).ifEmpty { null }
        val pathPart = (if (hash < 0) h else h.substring(0, hash)).substringBefore('?')
        if (pathPart.isEmpty()) return anchor?.let { "#$it" }
        if (pathPart.endsWith("/")) return null
        val path = join(from.substringBeforeLast('/', ""), decode(pathPart)) ?: return null
        if (path.isEmpty()) return null
        if (path == from && anchor != null) return "#$anchor"
        return FILE + path + (anchor?.let { "#$it" } ?: "")
    }

    /** A file link's path and anchor. */
    fun file(target: String): Pair<String, String?>? {
        if (!target.startsWith(FILE)) return null
        val rest = target.removePrefix(FILE)
        return rest.substringBefore('#') to rest.substringAfter('#', "").ifEmpty { null }
    }

    /** [rel] from folder [dir], as a path from the project's folder; null if it leaves it. */
    fun join(dir: String, rel: String): String? {
        val parts = if (rel.startsWith("/")) ArrayList() else dir.split('/').filter { it.isNotEmpty() }.toMutableList()
        for (p in rel.split('/')) {
            when (p) {
                "", "." -> {}
                ".." -> if (parts.isEmpty()) return null else parts.removeAt(parts.size - 1)
                else -> parts.add(p)
            }
        }
        return parts.joinToString("/")
    }

    private fun decode(s: String): String = runCatching { java.net.URLDecoder.decode(s.replace("+", "%2B"), "UTF-8") }.getOrDefault(s)

    /** Whether a link may be opened outside the app. */
    fun isWeb(target: String): Boolean = Regex("^(https?://|mailto:)", RegexOption.IGNORE_CASE).containsMatchIn(target)
}

/**
 * A small Markdown reader for Claude's answers: headings, paragraphs,
 * emphasis, inline code, links, lists (nested), quotes, fenced code, tables
 * and rules. Not all of CommonMark; what Claude writes.
 */
object Markdown {
    private val fence = Regex("^ {0,3}(`{3,}|~{3,})\\s*([^`\\s]*).*$")
    private val mathOpen = Regex("^ {0,3}\\$\\$(.*)$")
    private val htmlOpen = Regex("^ {0,3}<(!--|/?[A-Za-z][A-Za-z0-9-]*(\\s|/|>|$))")
    private val alertLine = Regex("^\\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)]\\s*$", RegexOption.IGNORE_CASE)
    private val taskMark = Regex("^\\[([ xX])]\\s+(.*)$")
    private val frontMatter = Regex("^---[ \\t]*\\n([\\s\\S]*?)\\n(?:---|\\.\\.\\.)[ \\t]*(?:\\n|$)")
    private val footnoteDef = Regex("^ {0,3}\\[\\^([^\\]\\s]+)]:[ \\t]?(.*)$")
    private val picture = Regex("\\.(png|jpe?g|gif|webp|svg)$", RegexOption.IGNORE_CASE)
    /** A picture in text: linked (`[![alt](src)](href)`), plain (`![alt](src)`) or HTML's `<img>`. */
    private val inlinePicture = Regex(
        "\\[!\\[([^\\]]*)]\\(<?([^)\\s>]+)>?(?:\\s+\"[^\"]*\")?\\)]\\(<?([^)\\s>]+)>?(?:\\s+\"[^\"]*\")?\\)" +
            "|!\\[([^\\]]*)]\\(<?([^)\\s>]+)>?(?:\\s+\"[^\"]*\")?\\)" +
            "|<img\\s[^>]*>",
        RegexOption.IGNORE_CASE,
    )
    private val heading = Regex("^ {0,3}(#{1,6})\\s+(.*?)\\s*#*\\s*$")
    private val rule = Regex("^ {0,3}([-*_])(\\s*\\1){2,}\\s*$")
    private val quote = Regex("^ {0,3}>\\s?(.*)$")
    private val listItem = Regex("^(\\s*)([-*+]|\\d{1,9}[.)])(\\s+)(.*)$")
    private val tableSep = Regex("^\\s*\\|?\\s*:?-{1,}:?\\s*(\\|\\s*:?-{1,}:?\\s*)*\\|?\\s*$")
    private val url = Regex("https?://[^\\s<>()\\[\\]]+[^\\s<>()\\[\\].,;:!?'\"*_]")

    fun parse(text: String, style: MdStyle = MdStyle()): List<MdBlock> =
        blocks(text.replace("\r\n", "\n").replace('\t', ' ').split('\n'), style, null)

    /** File names shown as Markdown. */
    fun isMarkdown(path: String): Boolean = Regex("\\.(md|markdown|mdown|mkd|mdx)$", RegexOption.IGNORE_CASE).containsMatchIn(path)

    /**
     * A Markdown file ([path] from the project's folder) as Shed's desktop
     * reads it: GitHub's flavour plus front matter (as YAML code), footnotes
     * (at the end, numbered as referred to), GitHub's alerts, tasks, tables'
     * alignment, diagrams and math (drawn by the workspace), the file's own
     * pictures as blocks, and HTML as the words it holds. Links are
     * resolved ([MdLinks]); ones that lead nowhere safe are plain text.
     */
    fun parseDoc(text: String, path: String, style: MdStyle = MdStyle()): List<MdBlock> {
        var body = text.replace("\r\n", "\n").replace('\r', '\n')
        val out = ArrayList<MdBlock>()
        frontMatter.find(body)?.let {
            out.add(MdBlock.Code("yaml", it.groupValues[1]))
            body = body.substring(it.range.last + 1)
        }
        val (rest, defs) = takeFootnotes(body.replace('\t', ' ').split('\n'))
        val doc = DocRead(path, defs)
        out.addAll(blocks(rest, style, doc))
        val notes = ArrayList<MdFootnote>()
        var n = 0
        while (n < doc.referred.size) {
            val label = doc.referred[n]
            val parts = blocks(defs[label].orEmpty().split('\n'), style, doc).filterIsInstance<MdBlock.Paragraph>()
            val note = buildAnnotatedString {
                parts.forEachIndexed { i, p ->
                    if (i > 0) append("\n")
                    append(p.text)
                }
            }
            notes.add(MdFootnote(n + 1, label, note))
            n++
        }
        if (notes.isNotEmpty()) out.add(MdBlock.Footnotes(notes))
        val used = notes.map { it.anchor }.toMutableSet()
        return anchored(out, used)
    }

    /** A heading's anchor as GitHub makes it: lower case, punctuation left out, spaces as hyphens. */
    fun slug(heading: String): String = buildString {
        for (c in heading.trim()) {
            when {
                c == ' ' -> append('-')
                c == '-' || c == '_' || c.isLetterOrDigit() || Character.getType(c).let { it == Character.NON_SPACING_MARK.toInt() || it == Character.COMBINING_SPACING_MARK.toInt() } -> append(c)
            }
        }
    }.lowercase()

    /** Headings with their anchors, repeats numbered (`-1`, `-2`) as on GitHub. */
    private fun anchored(blocks: List<MdBlock>, used: MutableSet<String>): List<MdBlock> = blocks.map { b ->
        when (b) {
            is MdBlock.Heading -> {
                val base = slug(b.text.text)
                var name = base
                var k = 0
                while (name in used) name = "$base-${++k}"
                used.add(name)
                b.copy(anchor = name)
            }
            is MdBlock.Quote -> b.copy(blocks = anchored(b.blocks, used))
            is MdBlock.ListBlock -> b.copy(items = b.items.map { anchored(it, used) })
            else -> b
        }
    }

    /** Footnotes' definitions taken out of the lines (not inside code), by label. */
    private fun takeFootnotes(input: List<String>): Pair<List<String>, Map<String, String>> {
        val lines = input.toMutableList()
        val defs = LinkedHashMap<String, String>()
        var open: String? = null
        var i = 0
        while (i < lines.size) {
            val line = lines[i]
            val f = fence.matchEntire(line)
            if (open != null) {
                if (f != null && closesFence(line, open)) open = null
                i++
                continue
            }
            if (f != null) {
                open = f.groupValues[1]
                i++
                continue
            }
            val d = footnoteDef.matchEntire(line)
            if (d == null) {
                i++
                continue
            }
            val body = arrayListOf(d.groupValues[2])
            lines[i] = ""
            var j = i + 1
            while (j < lines.size) {
                val l = lines[j]
                if (l.isBlank()) {
                    val next = lines.drop(j + 1).firstOrNull { it.isNotBlank() }
                    if (next != null && next.startsWith("    ")) {
                        body.add("")
                        lines[j++] = ""
                        continue
                    }
                    break
                }
                if (l.startsWith("    ")) body.add(l.drop(4))
                else if (footnoteDef.matches(l) || body.last().isEmpty()) break
                else body.add(l)
                lines[j++] = ""
            }
            defs.putIfAbsent(d.groupValues[1], body.joinToString("\n"))
            i = j
        }
        return lines to defs
    }

    /** A fenced block of a file: diagrams and math are drawn, the rest is code. */
    private fun docCode(lang: String, code: String): MdBlock = when (lang.lowercase()) {
        "mermaid" -> MdBlock.Diagram(MarkdownPictureKind.Mermaid, code)
        "dot", "graphviz", "gv" -> MdBlock.Diagram(MarkdownPictureKind.Dot, code)
        "math", "latex", "tex" -> MdBlock.Math(code.trim())
        else -> MdBlock.Code(lang, code)
    }

    /** A paragraph of a file: the project's pictures in it are blocks of their own. */
    private fun docParagraph(text: String, style: MdStyle, doc: DocRead): List<MdBlock> {
        val out = ArrayList<MdBlock>()
        var from = 0
        fun text(upTo: Int) {
            val part = text.substring(from, upTo)
            if (part.isNotBlank()) {
                val t = trimmed(inline(part, style, doc))
                if (t.text.isNotBlank()) out.add(MdBlock.Paragraph(t))
            }
        }
        for (m in inlinePicture.findAll(text)) {
            val g = m.groupValues
            val (alt, url, link) = when {
                g[2].isNotEmpty() -> Triple(g[1], g[2], g[3])
                g[5].isNotEmpty() -> Triple(g[4], g[5], "")
                else -> Triple(attr(m.value, "alt").orEmpty(), attr(m.value, "src").orEmpty(), "")
            }
            if (url.isEmpty() || Regex("^[a-z][a-z0-9+.-]*:", RegexOption.IGNORE_CASE).containsMatchIn(url) || url.startsWith("//")) continue
            text(m.range.first)
            val clean = runCatching { java.net.URLDecoder.decode(url.substringBefore('?').substringBefore('#').replace("+", "%2B"), "UTF-8") }.getOrDefault(url)
            val path = if (picture.containsMatchIn(clean)) MdLinks.join(doc.from.substringBeforeLast('/', ""), clean)?.ifEmpty { null } else null
            out.add(MdBlock.Image(path, url, decodeEntities(alt).trim(), link.ifEmpty { null }?.let { MdLinks.resolve(it, doc.from) }))
            from = m.range.last + 1
        }
        text(text.length)
        return out
    }

    /** Without white space at either end. */
    private fun trimmed(s: AnnotatedString): AnnotatedString {
        val start = s.text.indexOfFirst { !it.isWhitespace() }
        if (start < 0) return AnnotatedString("")
        val end = s.text.indexOfLast { !it.isWhitespace() } + 1
        return if (start == 0 && end == s.length) s else s.subSequence(start, end)
    }

    /** An attribute's value in an HTML tag. */
    private fun attr(tag: String, name: String): String? {
        val m = Regex("(?:^|\\s)$name\\s*=\\s*(?:\"([^\"]*)\"|'([^']*)'|([^\\s\"'>]+))", RegexOption.IGNORE_CASE).find(tag) ?: return null
        return decodeEntities(m.groupValues.drop(1).firstOrNull { it.isNotEmpty() }.orEmpty())
    }

    private val entities = mapOf(
        "amp" to "&", "lt" to "<", "gt" to ">", "quot" to "\"", "apos" to "'", "nbsp" to "\u00a0", "copy" to "©", "reg" to "®",
        "mdash" to "—", "ndash" to "–", "hellip" to "…", "middot" to "·", "times" to "×",
    )

    /** HTML's character references, as the characters. */
    fun decodeEntities(s: String): String {
        if ('&' !in s) return s
        return Regex("&(#[xX][0-9a-fA-F]{1,6}|#[0-9]{1,7}|[a-zA-Z]{2,8});").replace(s) { m ->
            val e = m.groupValues[1]
            if (e.startsWith("#")) {
                val n = if (e.length > 1 && (e[1] == 'x' || e[1] == 'X')) e.drop(2).toIntOrNull(16) else e.drop(1).toIntOrNull()
                if (n != null && n in 1..0x10FFFF && n !in 0xD800..0xDFFF) String(Character.toChars(n)) else m.value
            } else {
                entities[e.lowercase()] ?: m.value
            }
        }
    }

    private fun closesFence(line: String, marker: String): Boolean {
        val t = line.trim()
        return t.length >= marker.length && t.all { it == marker[0] }
    }

    private fun indentOf(line: String) = line.length - line.trimStart(' ').length

    private fun startsBlock(line: String): Boolean =
        fence.matches(line) || heading.matches(line) || quote.matches(line) || listItem.matches(line) || rule.matches(line)

    private fun blocks(lines: List<String>, style: MdStyle, doc: DocRead?): List<MdBlock> {
        val out = ArrayList<MdBlock>()
        var i = 0
        while (i < lines.size) {
            val line = lines[i]
            if (line.isBlank()) {
                i++
                continue
            }
            val f = fence.matchEntire(line)
            if (f != null) {
                val marker = f.groupValues[1]
                val code = ArrayList<String>()
                i++
                while (i < lines.size && !closesFence(lines[i], marker)) {
                    code.add(lines[i])
                    i++
                }
                i++ // the closing fence
                out.add(if (doc != null) docCode(f.groupValues[2], code.joinToString("\n")) else MdBlock.Code(f.groupValues[2], code.joinToString("\n")))
                continue
            }
            if (doc != null) {
                val math = mathOpen.matchEntire(line)
                if (math != null) {
                    val first = math.groupValues[1]
                    if ("$$" in first) {
                        out.add(MdBlock.Math(first.substringBefore("$$").trim()))
                        i++
                        continue
                    }
                    val tex = arrayListOf(first)
                    i++
                    while (i < lines.size && "$$" !in lines[i]) tex.add(lines[i++])
                    if (i < lines.size) tex.add(lines[i++].substringBefore("$$"))
                    out.add(MdBlock.Math(tex.joinToString("\n").trim()))
                    continue
                }
                if (htmlOpen.containsMatchIn(line)) {
                    val html = ArrayList<String>()
                    while (i < lines.size && lines[i].isNotBlank()) html.add(lines[i++])
                    out.addAll(docParagraph(html.joinToString(" ").replace(Regex("\\s+"), " "), style, doc))
                    continue
                }
            }
            val h = heading.matchEntire(line)
            if (h != null) {
                out.add(MdBlock.Heading(h.groupValues[1].length, inline(h.groupValues[2], style, doc)))
                i++
                continue
            }
            if (rule.matches(line)) {
                out.add(MdBlock.Rule)
                i++
                continue
            }
            if (quote.matches(line)) {
                val inner = ArrayList<String>()
                while (i < lines.size && lines[i].isNotBlank()) {
                    val m = quote.matchEntire(lines[i])
                    inner.add(m?.groupValues?.get(1) ?: lines[i])
                    i++
                }
                val alert = if (doc != null) inner.firstOrNull()?.let { alertLine.matchEntire(it.trim()) } else null
                if (alert != null) {
                    val kind = MdAlert.entries.first { it.name.equals(alert.groupValues[1], ignoreCase = true) }
                    out.add(MdBlock.Quote(blocks(inner.drop(1), style, doc), kind))
                } else {
                    out.add(MdBlock.Quote(blocks(inner, style, doc)))
                }
                continue
            }
            val item = listItem.matchEntire(line)
            if (item != null) {
                val (block, next) = list(lines, i, style, doc)
                out.add(block)
                i = next
                continue
            }
            if ('|' in line && i + 1 < lines.size && tableSep.matches(lines[i + 1]) && '-' in lines[i + 1]) {
                val header = cells(line).map { inline(it, style, doc) }
                val align = if (doc == null) emptyList() else cells(lines[i + 1]).map {
                    when {
                        it.startsWith(":") && it.endsWith(":") -> MdAlign.Center
                        it.endsWith(":") -> MdAlign.Right
                        it.startsWith(":") -> MdAlign.Left
                        else -> MdAlign.Start
                    }
                }
                i += 2
                val rows = ArrayList<List<AnnotatedString>>()
                while (i < lines.size && lines[i].isNotBlank() && '|' in lines[i]) {
                    rows.add(cells(lines[i]).map { inline(it, style, doc) })
                    i++
                }
                out.add(MdBlock.Table(header, rows, align))
                continue
            }
            val para = ArrayList<String>()
            while (i < lines.size && lines[i].isNotBlank() && (para.isEmpty() || !startsBlock(lines[i]))) {
                para.add(lines[i].trim())
                i++
            }
            if (doc != null) out.addAll(docParagraph(joinLines(para), style, doc))
            else out.add(MdBlock.Paragraph(inline(joinLines(para), style)))
        }
        return out
    }

    /** Lines of a paragraph: soft breaks become spaces; two trailing spaces or `\` keep the break. */
    private fun joinLines(lines: List<String>): String = buildString {
        lines.forEachIndexed { index, l ->
            if (index > 0) append(if (lines[index - 1].endsWith("\\")) "\n" else " ")
            append(l.removeSuffix("\\"))
        }
    }

    private fun cells(line: String): List<String> {
        var t = line.trim()
        if (t.startsWith("|")) t = t.drop(1)
        if (t.endsWith("|")) t = t.dropLast(1)
        return t.split('|').map { it.trim() }
    }

    private fun list(lines: List<String>, from: Int, style: MdStyle, doc: DocRead?): Pair<MdBlock, Int> {
        val first = listItem.matchEntire(lines[from])!!
        val indent = first.groupValues[1].length
        val ordered = first.groupValues[2].first().isDigit()
        val start = if (ordered) first.groupValues[2].dropLast(1).toIntOrNull() ?: 1 else 1
        val items = ArrayList<List<MdBlock>>()
        val tasks = ArrayList<Boolean?>()
        var i = from
        while (i < lines.size) {
            val m = listItem.matchEntire(lines[i]) ?: break
            if (m.groupValues[1].length != indent || m.groupValues[2].first().isDigit() != ordered) break
            val offset = indent + m.groupValues[2].length + m.groupValues[3].length.coerceAtMost(4)
            val body = arrayListOf(m.groupValues[4])
            i++
            while (i < lines.size) {
                val l = lines[i]
                if (l.isBlank()) {
                    val next = (i + 1 until lines.size).firstOrNull { lines[it].isNotBlank() }
                    if (next != null && indentOf(lines[next]) >= offset) {
                        body.add("")
                        i++
                        continue
                    }
                    break
                }
                val lead = indentOf(l)
                when {
                    lead >= offset -> body.add(l.drop(offset))
                    lead > indent && listItem.matches(l) -> body.add(l.drop(lead.coerceAtMost(offset)))
                    listItem.matches(l) || startsBlock(l) -> break
                    else -> body.add(l.trim()) // a lazy continuation of the item's paragraph
                }
                i++
            }
            val task = if (doc != null) taskMark.matchEntire(body[0]) else null
            tasks.add(task?.let { it.groupValues[1] != " " })
            if (task != null) body[0] = task.groupValues[2]
            items.add(blocks(body, style, doc))
            // A blank line between items keeps the list going.
            var j = i
            while (j < lines.size && lines[j].isBlank()) j++
            val nextItem = lines.getOrNull(j)?.let { listItem.matchEntire(it) }
            if (j > i && nextItem != null && nextItem.groupValues[1].length == indent) i = j
        }
        return MdBlock.ListBlock(ordered, start, items, if (tasks.any { it != null }) tasks else emptyList()) to i
    }

    /** Inline Markdown as styled text. */
    fun inline(text: String, style: MdStyle = MdStyle()): AnnotatedString = buildAnnotatedString { emit(this, text, style, null, null) }

    private fun inline(text: String, style: MdStyle, doc: DocRead?): AnnotatedString {
        doc?.brokeAt = -1
        return buildAnnotatedString { emit(this, text, style, doc, if (doc != null) HtmlStyle() else null) }
    }

    /** What HTML's tags in a file's text set (`<b>`, `<kbd>`…). */
    private class HtmlStyle(var bold: Int = 0, var italic: Int = 0, var strike: Int = 0, var code: Int = 0)

    private val breaking = setOf("br", "p", "div", "li", "tr", "summary", "details", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "table", "ul", "ol", "blockquote", "pre")

    private fun emit(b: AnnotatedString.Builder, s: String, style: MdStyle, doc: DocRead? = null, html: HtmlStyle? = null) {
        var i = 0
        val plain = StringBuilder()
        fun flush() {
            if (plain.isNotEmpty()) {
                if (doc == null || html == null) {
                    b.append(plain.toString())
                } else {
                    var t = decodeEntities(plain.toString())
                    // After a line HTML broke, no space starts the next.
                    if (b.length == 0 || b.length == doc.brokeAt) t = t.trimStart(' ')
                    val styles = buildList {
                        if (html.bold > 0) add(SpanStyle(fontWeight = FontWeight.Bold))
                        if (html.italic > 0) add(SpanStyle(fontStyle = FontStyle.Italic))
                        if (html.strike > 0) add(SpanStyle(textDecoration = TextDecoration.LineThrough))
                        if (html.code > 0) add(style.code)
                    }
                    if (styles.isEmpty()) b.append(t) else b.withStyle(styles.reduce { x, y -> x.merge(y) }) { append(t) }
                }
                plain.clear()
            }
        }
        val escapes = if (doc != null) "\\`*_{}[]()#+-.!|~<>$^&" else "\\`*_{}[]()#+-.!|~<>"
        while (i < s.length) {
            val c = s[i]
            if (doc != null) {
                val used = docSpan(b, s, i, style, doc, html!!, ::flush)
                if (used > 0) {
                    i += used
                    continue
                }
            }
            when {
                c == '\\' && i + 1 < s.length && s[i + 1] in escapes -> {
                    plain.append(s[i + 1])
                    i += 2
                }
                c == '`' -> {
                    var run = 0
                    while (i + run < s.length && s[i + run] == '`') run++
                    val ticks = "`".repeat(run)
                    val end = s.indexOf(ticks, i + run)
                    if (end < 0) {
                        plain.append(ticks)
                        i += run
                    } else {
                        flush()
                        var code = s.substring(i + run, end)
                        if (code.length > 2 && code.startsWith(' ') && code.endsWith(' ')) code = code.substring(1, code.length - 1)
                        b.withStyle(style.code) { append(code) }
                        i = end + run
                    }
                }
                (c == '*' || c == '_') && s.startsWith("$c$c", i) -> {
                    val end = s.indexOf("$c$c", i + 2)
                    if (end > i + 2) {
                        flush()
                        b.withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { emit(b, s.substring(i + 2, end), style, doc, html) }
                        i = end + 2
                    } else {
                        plain.append("$c$c")
                        i += 2
                    }
                }
                c == '~' && s.startsWith("~~", i) -> {
                    val end = s.indexOf("~~", i + 2)
                    if (end > i + 2) {
                        flush()
                        b.withStyle(SpanStyle(textDecoration = TextDecoration.LineThrough)) { emit(b, s.substring(i + 2, end), style, doc, html) }
                        i = end + 2
                    } else {
                        plain.append("~~")
                        i += 2
                    }
                }
                (c == '*' || c == '_') && emphasisOpens(s, i) -> {
                    val end = emphasisCloses(s, i + 1, c)
                    if (end > 0) {
                        flush()
                        b.withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { emit(b, s.substring(i + 1, end), style, doc, html) }
                        i = end + 1
                    } else {
                        plain.append(c)
                        i++
                    }
                }
                c == '[' -> {
                    val close = matching(s, i, '[', ']')
                    if (close > 0 && close + 1 < s.length && s[close + 1] == '(') {
                        val paren = matching(s, close + 1, '(', ')')
                        if (paren > 0) {
                            flush()
                            val written = s.substring(close + 2, paren).trim().substringBefore(' ').removeSurrounding("<", ">")
                            val target = if (doc != null) MdLinks.resolve(written, doc.from) else written
                            if (target == null) {
                                emit(b, s.substring(i + 1, close), style, doc, html)
                            } else {
                                doc?.let { it.inLink++ }
                                b.withLink(LinkAnnotation.Url(target, TextLinkStyles(style.link))) {
                                    emit(b, s.substring(i + 1, close), style, doc, html)
                                }
                                doc?.let { it.inLink-- }
                            }
                            i = paren + 1
                            continue
                        }
                    }
                    plain.append(c)
                    i++
                }
                c == '<' && (s.startsWith("<http://", i) || s.startsWith("<https://", i)) && s.indexOf('>', i) > 0 -> {
                    flush()
                    val end = s.indexOf('>', i)
                    val target = s.substring(i + 1, end)
                    b.withLink(LinkAnnotation.Url(target, TextLinkStyles(style.link))) { append(target) }
                    i = end + 1
                }
                c == 'h' && (s.startsWith("http://", i) || s.startsWith("https://", i)) && (i == 0 || !s[i - 1].isLetterOrDigit()) -> {
                    val m = url.find(s, i)
                    if (m != null && m.range.first == i) {
                        flush()
                        b.withLink(LinkAnnotation.Url(m.value, TextLinkStyles(style.link))) { append(m.value) }
                        i = m.range.last + 1
                    } else {
                        plain.append(c)
                        i++
                    }
                }
                else -> {
                    plain.append(c)
                    i++
                }
            }
        }
        flush()
    }

    /**
     * What only a file's text has, at [i]: footnote numbers, math, pictures
     * on the web (their words) and HTML's tags. How many characters it took
     * (0: none of these).
     */
    private fun docSpan(b: AnnotatedString.Builder, s: String, i: Int, style: MdStyle, doc: DocRead, html: HtmlStyle, flush: () -> Unit): Int {
        val c = s[i]
        val rest = s.substring(i)
        when (c) {
            '[' -> {
                val m = Regex("^\\[\\^([^\\]\\s]+)]").find(rest) ?: return 0
                val label = m.groupValues[1]
                if (label !in doc.defs) return 0
                flush()
                var n = doc.referred.indexOf(label) + 1
                if (n == 0) {
                    doc.referred.add(label)
                    n = doc.referred.size
                }
                b.withLink(LinkAnnotation.Url("#fn-$label", TextLinkStyles(style.link.merge(style.sup)))) { append("[$n]") }
                return m.value.length
            }
            '$' -> {
                val display = Regex("^\\$\\$((?:\\\\.|[^$\\\\])+?)\\$\\$").find(rest)
                val m = display ?: Regex("^\\$(?![\\s$])((?:\\\\.|[^$\\\\\\n])+?)(?<!\\s)\\$(?!\\d)").find(rest) ?: return 0
                flush()
                b.withStyle(style.math) { append(m.groupValues[1].trim()) }
                return m.value.length
            }
            '!' -> {
                val m = Regex("^!\\[([^\\]]*)]\\(<?([^)\\s>]+)>?(?:\\s+\"[^\"]*\")?\\)").find(rest) ?: return 0
                flush()
                val words = decodeEntities(m.groupValues[1]).trim().ifEmpty { "picture" }
                val target = MdLinks.resolve(m.groupValues[2], doc.from)
                if (target != null && MdLinks.isWeb(target) && doc.inLink == 0) b.withLink(LinkAnnotation.Url(target, TextLinkStyles(style.link))) { append(words) } else b.append(words)
                return m.value.length
            }
            '<' -> {
                if (rest.startsWith("<!--")) {
                    flush()
                    val end = rest.indexOf("-->")
                    return if (end < 0) rest.length else end + 3
                }
                if (rest.startsWith("<http://") || rest.startsWith("<https://")) return 0
                val m = Regex("^<(/?)([a-zA-Z][a-zA-Z0-9-]*)([^>]*)>").find(rest) ?: return 0
                flush()
                val closing = m.groupValues[1] == "/"
                val step = if (closing) -1 else 1
                when (val name = m.groupValues[2].lowercase()) {
                    "b", "strong" -> html.bold = (html.bold + step).coerceAtLeast(0)
                    "i", "em" -> html.italic = (html.italic + step).coerceAtLeast(0)
                    "s", "del", "strike" -> html.strike = (html.strike + step).coerceAtLeast(0)
                    "code", "kbd", "tt" -> html.code = (html.code + step).coerceAtLeast(0)
                    "img" -> if (!closing) {
                        val words = (attr(m.groupValues[3], "alt") ?: "").trim().ifEmpty { "picture" }
                        b.append(words)
                    }
                    else -> if (name in breaking && b.length > 0 && b.length != doc.brokeAt) {
                        b.append("\n")
                        doc.brokeAt = b.length
                    }
                }
                return m.value.length
            }
        }
        return 0
    }

    private fun emphasisOpens(s: String, i: Int): Boolean {
        val next = s.getOrNull(i + 1) ?: return false
        if (next.isWhitespace()) return false
        // `_` inside a word (snake_case) is not emphasis.
        return !(s[i] == '_' && i > 0 && s[i - 1].isLetterOrDigit())
    }

    private fun emphasisCloses(s: String, from: Int, c: Char): Int {
        var j = from
        while (j < s.length) {
            if (s[j] == '`') {
                val end = s.indexOf('`', j + 1)
                if (end < 0) return -1
                j = end + 1
                continue
            }
            if (s[j] == c && j > from && !s[j - 1].isWhitespace() &&
                !(c == '_' && s.getOrNull(j + 1)?.isLetterOrDigit() == true) &&
                s.getOrNull(j + 1) != c
            ) {
                return j
            }
            j++
        }
        return -1
    }

    private fun matching(s: String, open: Int, a: Char, z: Char): Int {
        var depth = 0
        var j = open
        while (j < s.length) {
            when (s[j]) {
                '\\' -> j++
                a -> depth++
                z -> {
                    depth--
                    if (depth == 0) return j
                }
            }
            j++
        }
        return -1
    }
}
