package dev.shed

import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import dev.shed.api.MarkdownPictureKind
import dev.shed.ui.ai.Markdown
import dev.shed.ui.ai.MdAlert
import dev.shed.ui.ai.MdAlign
import dev.shed.ui.ai.MdBlock
import dev.shed.ui.ai.MdLinks
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Markdown files as their View reads them (`Markdown.parseDoc`), as the desktop and web app do. */
class MarkdownDocTest {
    private fun links(t: AnnotatedString) = t.getLinkAnnotations(0, t.length).map { t.text.substring(it.start, it.end) to (it.item as LinkAnnotation.Url).url }

    @Test
    fun knowsMarkdownFilesByName() {
        for (p in listOf("README.md", "a/b.markdown", "x.MDOWN", "y.mkd", "z.mdx")) assertTrue(p, Markdown.isMarkdown(p))
        assertTrue(!Markdown.isMarkdown("main.rs"))
    }

    @Test
    fun headingsGetGithubAnchors() {
        assertEquals("quick-start", Markdown.slug("Quick start!"))
        assertEquals("whats-new-in-20", Markdown.slug("What's new in 2.0?"))
        assertEquals("ünïcode--more", Markdown.slug("Ünïcode & more"))
        val blocks = Markdown.parseDoc("# Intro\n\nText[^n].\n\n## Usage\n\n## Usage\n\n### Usage\n\n[^n]: A note.\n", "README.md")
        assertEquals(listOf("intro", "usage", "usage-1", "usage-2"), blocks.filterIsInstance<MdBlock.Heading>().map { it.anchor })
    }

    @Test
    fun linksGoToTheWebAnchorsOrTheProjectAndNothingElse() {
        assertEquals("https://x.org/a", MdLinks.resolve("https://x.org/a", "README.md"))
        assertEquals("#usage", MdLinks.resolve("#usage", "README.md"))
        assertEquals("shed-file:docs/guide.md#keys", MdLinks.resolve("guide.md#keys", "docs/a.md"))
        assertEquals("shed-file:src/main.rs", MdLinks.resolve("../src/main.rs", "docs/a.md"))
        assertEquals("shed-file:Cargo.toml", MdLinks.resolve("/Cargo.toml", "docs/a.md"))
        assertEquals("#top", MdLinks.resolve("a.md#top", "docs/a.md"))
        assertEquals("shed-file:my notes.md", MdLinks.resolve("my%20notes.md", "README.md"))
        assertEquals("docs/guide.md" to "keys", MdLinks.file("shed-file:docs/guide.md#keys"))
        for (bad in listOf("javascript:alert(1)", "JaVaScRiPt:x", "data:text/html,x", "file:///etc/passwd", "//evil.org/x", "../../outside.md", "docs/")) {
            assertNull(bad, MdLinks.resolve(bad, "docs/a.md"))
        }
        val p = Markdown.parseDoc("[ok](https://e.com) [bad](javascript:alert(1)) [file](src/main.rs)", "README.md").single() as MdBlock.Paragraph
        assertEquals("ok bad file", p.text.text)
        assertEquals(listOf("ok" to "https://e.com", "file" to "shed-file:src/main.rs"), links(p.text))
    }

    @Test
    fun theFilesOwnPicturesAreBlocksAndWebOnesTheirWords() {
        val blocks = Markdown.parseDoc(
            "Look: ![the logo](../assets/logo.png \"Logo\") and [![CI](https://ci.example/badge.svg)](https://ci.example)\n\n" +
                "[![shot](shot.webp)](https://shed.dev)\n\n<p align=\"center\"><img src=\"banner.svg\" alt=\"Banner\" width=\"600\"></p>\n",
            "docs/a.md",
        )
        assertEquals(listOf("Paragraph", "Image", "Paragraph", "Image", "Image"), blocks.map { it::class.simpleName })
        assertEquals(MdBlock.Image("assets/logo.png", "../assets/logo.png", "the logo", null), blocks[1])
        val after = (blocks[2] as MdBlock.Paragraph).text
        assertEquals("and CI", after.text)
        assertEquals(listOf("CI" to "https://ci.example"), links(after))
        assertEquals(MdBlock.Image("docs/shot.webp", "shot.webp", "shot", "https://shed.dev"), blocks[3])
        assertEquals("docs/banner.svg", (blocks[4] as MdBlock.Image).path)
        assertEquals("Banner", (blocks[4] as MdBlock.Image).alt)
        assertNull((Markdown.parseDoc("![x](../../up.png)", "docs/a.md").single() as MdBlock.Image).path)
        assertNull((Markdown.parseDoc("![x](notes.txt)", "a.md").single() as MdBlock.Image).path)
    }

    @Test
    fun alertsAndFrontMatter() {
        val blocks = Markdown.parseDoc("---\ntitle: Shed\n---\n\n> [!WARNING]\n> Mind the gap.\n\n> plain\n", "a.md")
        assertEquals(MdBlock.Code("yaml", "title: Shed"), blocks[0])
        val alert = blocks[1] as MdBlock.Quote
        assertEquals(MdAlert.Warning, alert.alert)
        assertEquals("Mind the gap.", (alert.blocks.single() as MdBlock.Paragraph).text.text)
        assertNull((blocks[2] as MdBlock.Quote).alert)
    }

    @Test
    fun footnotesComeAtTheEndNumberedAsReferredTo() {
        val blocks = Markdown.parseDoc(
            "One[^b] and two[^a], again[^b].\n\n[^a]: First *note*.\n[^b]: Second.\n\n[^c]: Never used.\n\nEnd.\n\n```\n[^a]: not a note\n```\n",
            "a.md",
        )
        val p = (blocks[0] as MdBlock.Paragraph).text
        assertEquals("One[1] and two[2], again[1].", p.text)
        assertEquals(listOf("#fn-b", "#fn-a", "#fn-b"), links(p).map { it.second })
        assertEquals("End.", (blocks[1] as MdBlock.Paragraph).text.text)
        assertEquals(MdBlock.Code("", "[^a]: not a note"), blocks[2])
        val notes = (blocks[3] as MdBlock.Footnotes).items
        assertEquals(listOf(Triple(1, "b", "Second."), Triple(2, "a", "First note.")), notes.map { Triple(it.number, it.label, it.text.text) })
        assertTrue(notes[1].text.spanStyles.any { it.item.fontStyle == FontStyle.Italic })
    }

    @Test
    fun listsTablesCodeDiagramsAndMath() {
        val md = listOf(
            "- [x] done", "- [ ] todo", "  1. nested", "", "3. three", "4. four", "",
            "| a | b | c |", "|:--|:-:|--:|", "| 1 | **2** | 3 |", "",
            "```rust", "fn main() {}", "```", "",
            "```mermaid", "flowchart LR", "  A-->B", "```", "",
            "```graphviz", "digraph { a }", "```", "",
            "$$", "E = mc^2", "$$", "",
            "Inline \$x^2\$ here, costs \$5 and \$6.",
        ).joinToString("\n")
        val blocks = Markdown.parseDoc(md, "a.md")
        val lists = blocks.filterIsInstance<MdBlock.ListBlock>()
        assertEquals(listOf(true, false), lists[0].tasks)
        assertTrue(lists[0].items[1].any { it is MdBlock.ListBlock && it.ordered })
        assertEquals(3, lists[1].start)
        val table = blocks.filterIsInstance<MdBlock.Table>().single()
        assertEquals(listOf(MdAlign.Left, MdAlign.Center, MdAlign.Right), table.align)
        assertTrue(table.rows[0][1].spanStyles.any { it.item.fontWeight == FontWeight.Bold })
        assertEquals(listOf(MdBlock.Code("rust", "fn main() {}")), blocks.filterIsInstance<MdBlock.Code>())
        assertEquals(
            listOf(MdBlock.Diagram(MarkdownPictureKind.Mermaid, "flowchart LR\n  A-->B"), MdBlock.Diagram(MarkdownPictureKind.Dot, "digraph { a }")),
            blocks.filterIsInstance<MdBlock.Diagram>(),
        )
        assertEquals(listOf(MdBlock.Math("E = mc^2")), blocks.filterIsInstance<MdBlock.Math>())
        val last = (blocks.last() as MdBlock.Paragraph).text
        assertEquals("Inline x^2 here, costs \$5 and \$6.", last.text)
    }

    @Test
    fun htmlShowsAsTheWordsItHolds() {
        val blocks = Markdown.parseDoc(
            "<!-- a comment -->\n\n<details>\n<summary>More &amp; less</summary>\n\nHidden *text*.\n\n</details>\n\nPress <kbd>Ctrl</kbd>+<kbd>C</kbd><br>to copy &lt;3 <b>now</b>\n",
            "a.md",
        )
        val paras = blocks.filterIsInstance<MdBlock.Paragraph>().map { it.text }
        assertEquals(listOf("More & less", "Hidden text.", "Press Ctrl+C\nto copy <3 now"), paras.map { it.text })
        val press = paras[2]
        val bold = press.spanStyles.single { it.item.fontWeight == FontWeight.Bold }
        assertEquals("now", press.text.substring(bold.start, bold.end))
        for (md in listOf("<", "<img", "<img src=>", "a <b c", "<div>ünï<b>cöde</div>", "&#xZZ; &#99999999; &", "<!-- open", "<details><summary>x")) {
            Markdown.parseDoc(md, "a.md")
        }
    }

    @Test
    fun answersAreReadAsBefore() {
        // Claude's answers keep their diagrams as code and their dollars.
        val blocks = Markdown.parse("```mermaid\ngraph TD; A-->B\n```\n\nCosts \$5 and \$6, <b>bold</b>\n\n- [x] done")
        assertEquals(MdBlock.Code("mermaid", "graph TD; A-->B"), blocks[0])
        assertEquals("Costs \$5 and \$6, <b>bold</b>", (blocks[1] as MdBlock.Paragraph).text.text)
        assertEquals(emptyList<Boolean?>(), (blocks[2] as MdBlock.ListBlock).tasks)
    }
}
