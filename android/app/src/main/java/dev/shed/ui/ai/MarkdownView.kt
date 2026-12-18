package dev.shed.ui.ai

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.size
import androidx.compose.material3.LocalTextStyle
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.material.icons.filled.CheckBox
import androidx.compose.material.icons.filled.CheckBoxOutlineBlank
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Lightbulb
import androidx.compose.material.icons.outlined.ReportProblem
import androidx.compose.material.icons.outlined.Warning
import androidx.compose.material.icons.outlined.NewReleases
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import dev.shed.R
import dev.shed.api.Highlight
import dev.shed.api.MarkdownPictureKind
import dev.shed.ui.logbook.copy
import dev.shed.ui.project.highlightLine
import dev.shed.ui.theme.LocalShed
import dev.shed.ui.theme.Mono

/** Claude's Markdown, laid out natively and selectable; [marks]: find's matches marked in it. */
@Composable
fun MarkdownView(text: String, modifier: Modifier = Modifier, marks: FindMarks? = null) {
    val shed = LocalShed.current
    val style = remember(shed) {
        MdStyle(
            code = SpanStyle(fontFamily = Mono, background = shed.text.copy(alpha = 0.08f), fontSize = 13.sp),
            link = SpanStyle(color = shed.accent, textDecoration = TextDecoration.Underline),
        )
    }
    val parsed = remember(text, style) { Markdown.parse(text, style) }
    val (all, now) = findStyles()
    val blocks = remember(parsed, marks, all, now) { if (marks == null) parsed else markBlocks(parsed, marks, all, now) }
    SelectionContainer(modifier) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for (block in blocks) Block(block)
        }
    }
}

/**
 * What a Markdown file's View adds to the blocks (`ui/project/MarkdownFile.kt`):
 * its pictures, diagrams and math drawn by the workspace, code coloured by it.
 */
interface MdFileHost {
    @Composable
    fun Picture(block: MdBlock.Image)

    /** A diagram, or math ([MarkdownPictureKind.Math]). */
    @Composable
    fun Drawing(kind: MarkdownPictureKind, source: String)

    /** A code block's colours per line, once the workspace gave them. */
    fun codeColours(lang: String, code: String): List<List<Highlight>>?
}

/** A block: of Claude's answer, or of a Markdown file when [file] is given (larger text, its own kinds of block). */
@Composable
internal fun Block(block: MdBlock, file: MdFileHost? = null) {
    val shed = LocalShed.current
    val context = LocalContext.current
    when (block) {
        is MdBlock.Paragraph -> {
            val reveal = rememberReveal(block.text)
            Text(block.text, style = if (file != null) MaterialTheme.typography.bodyLarge else MaterialTheme.typography.bodyMedium, onTextLayout = reveal.onLayout, modifier = reveal.modifier)
        }
        is MdBlock.Heading -> if (file != null) {
            Column(Modifier.padding(top = if (block.level <= 2) 8.dp else 4.dp)) {
                Text(
                    block.text,
                    style = when (block.level) {
                        1 -> MaterialTheme.typography.headlineSmall
                        2 -> MaterialTheme.typography.titleLarge
                        3 -> MaterialTheme.typography.titleMedium
                        else -> MaterialTheme.typography.titleSmall
                    },
                    fontWeight = FontWeight.SemiBold,
                    color = if (block.level >= 6) shed.textDim else Color.Unspecified,
                    modifier = Modifier.semantics { heading() },
                )
                if (block.level <= 2) HorizontalDivider(Modifier.padding(top = 4.dp), color = shed.divider)
            }
        } else {
            val reveal = rememberReveal(block.text)
            Text(
                block.text,
                style = when (block.level) {
                    1 -> MaterialTheme.typography.titleLarge
                    2 -> MaterialTheme.typography.titleMedium
                    else -> MaterialTheme.typography.titleSmall
                },
                fontWeight = FontWeight.SemiBold,
                onTextLayout = reveal.onLayout,
                modifier = reveal.modifier,
            )
        }
        is MdBlock.Code -> if (file != null) FileCode(block.code, file.codeColours(block.lang, block.code)) else Box(
            Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(6.dp))
                .background(shed.surface)
                .border(1.dp, shed.divider, RoundedCornerShape(6.dp)),
        ) {
            val code = block.marked ?: AnnotatedString(block.code)
            val reveal = rememberReveal(code)
            Text(
                code,
                fontFamily = Mono,
                fontSize = 12.sp,
                softWrap = false,
                onTextLayout = reveal.onLayout,
                modifier = Modifier.horizontalScroll(rememberScrollState()).padding(start = 10.dp, top = 10.dp, bottom = 10.dp, end = 40.dp).then(reveal.modifier),
            )
            IconButton(onClick = { copy(context, block.code) }, modifier = Modifier.align(androidx.compose.ui.Alignment.TopEnd)) {
                Icon(Icons.Default.ContentCopy, stringResource(R.string.copy), tint = shed.textDim)
            }
        }
        is MdBlock.Quote -> {
            val tone = when (block.alert) {
                null -> shed.divider
                MdAlert.Note -> shed.ansi[4]
                MdAlert.Tip -> shed.good
                MdAlert.Important -> shed.ansi[5]
                MdAlert.Warning -> shed.warn
                MdAlert.Caution -> shed.danger
            }
            Row(Modifier.height(IntrinsicSize.Min).then(if (block.alert != null) Modifier.background(tone.copy(alpha = 0.07f)) else Modifier)) {
                Box(Modifier.width(3.dp).fillMaxHeight().background(tone))
                Column(Modifier.padding(start = 10.dp, top = if (block.alert != null) 6.dp else 0.dp, bottom = if (block.alert != null) 6.dp else 0.dp, end = 6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    block.alert?.let { AlertTitle(it, tone) }
                    for (b in block.blocks) Block(b, file)
                }
            }
        }
        is MdBlock.ListBlock -> Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            block.items.forEachIndexed { index, item ->
                Row {
                    val task = block.tasks.getOrNull(index)
                    if (task != null) {
                        Icon(
                            if (task) Icons.Default.CheckBox else Icons.Default.CheckBoxOutlineBlank,
                            stringResource(if (task) R.string.md_done else R.string.md_todo),
                            tint = shed.textDim,
                            modifier = Modifier.padding(end = 6.dp, top = 2.dp).size(18.dp),
                        )
                    } else {
                        Text(
                            if (block.ordered) "${block.start + index}." else "•",
                            color = shed.textDim,
                            style = if (file != null) MaterialTheme.typography.bodyLarge else LocalTextStyle.current,
                            modifier = Modifier.widthIn(min = 20.dp).padding(end = 6.dp),
                        )
                    }
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) { for (b in item) Block(b, file) }
                }
            }
        }
        is MdBlock.Table -> if (file != null) FileTable(block) else Column(
            Modifier.horizontalScroll(rememberScrollState()).border(1.dp, shed.divider, RoundedCornerShape(4.dp)),
        ) {
            val columns = (listOf(block.header) + block.rows).maxOf { it.size }
            for ((r, row) in (listOf(block.header) + block.rows).withIndex()) {
                Row(if (r == 0) Modifier.background(shed.surface) else Modifier) {
                    for (c in 0 until columns) {
                        val cell = row.getOrNull(c) ?: AnnotatedString("")
                        val reveal = rememberReveal(cell)
                        Text(
                            cell,
                            onTextLayout = reveal.onLayout,
                            fontWeight = if (r == 0) FontWeight.SemiBold else null,
                            style = if (file != null) MaterialTheme.typography.bodyMedium else MaterialTheme.typography.bodySmall,
                            textAlign = when (block.align.getOrNull(c)) {
                                MdAlign.Center -> TextAlign.Center
                                MdAlign.Right -> TextAlign.End
                                MdAlign.Left -> TextAlign.Start
                                else -> null
                            },
                            modifier = Modifier.widthIn(min = 60.dp, max = 240.dp).padding(6.dp).then(reveal.modifier),
                        )
                    }
                }
                if (r == 0) HorizontalDivider(color = shed.divider)
            }
        }
        MdBlock.Rule -> HorizontalDivider(color = shed.divider)
        is MdBlock.Image -> file?.Picture(block)
        is MdBlock.Diagram -> file?.Drawing(block.kind, block.source)
        is MdBlock.Math -> file?.Drawing(MarkdownPictureKind.Math, block.tex)
        is MdBlock.Footnotes -> Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            HorizontalDivider(color = shed.divider, modifier = Modifier.padding(bottom = 4.dp))
            for (n in block.items) {
                Row {
                    Text("${n.number}.", color = shed.textDim, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.widthIn(min = 24.dp))
                    Text(n.text, color = shed.textDim, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
    }
}

/**
 * A file's table: columns as wide as their widest cell (60 to 240 dp, longer
 * words wrapping), aligned as the file says, scrolling sideways when wider
 * than the screen.
 */
@Composable
private fun FileTable(block: MdBlock.Table) {
    val shed = LocalShed.current
    val rows = listOf(block.header) + block.rows
    val columns = rows.maxOf { it.size }
    Layout(
        content = {
            for ((r, row) in rows.withIndex()) {
                for (c in 0 until columns) {
                    Box(
                        (if (r == 0) Modifier.background(shed.surface) else Modifier).drawBehind {
                            val y = size.height - 0.5f
                            drawLine(shed.divider, androidx.compose.ui.geometry.Offset(0f, y), androidx.compose.ui.geometry.Offset(size.width, y), 1f)
                        },
                    ) {
                        Text(
                            row.getOrNull(c) ?: AnnotatedString(""),
                            fontWeight = if (r == 0) FontWeight.SemiBold else null,
                            style = MaterialTheme.typography.bodyMedium,
                            textAlign = when (block.align.getOrNull(c)) {
                                MdAlign.Center -> TextAlign.Center
                                MdAlign.Right -> TextAlign.End
                                else -> TextAlign.Start
                            },
                            modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 6.dp),
                        )
                    }
                }
            }
        },
        modifier = Modifier.horizontalScroll(rememberScrollState()).border(1.dp, shed.divider, RoundedCornerShape(4.dp)),
    ) { measurables, _ ->
        val min = 60.dp.roundToPx()
        val max = 240.dp.roundToPx()
        val widths = IntArray(columns) { c -> rows.indices.maxOf { r -> measurables[r * columns + c].maxIntrinsicWidth(Int.MAX_VALUE) }.coerceIn(min, max) }
        val heights = IntArray(rows.size) { r -> (0 until columns).maxOf { c -> measurables[r * columns + c].minIntrinsicHeight(widths[c]) } }
        val placeables = measurables.mapIndexed { i, m -> m.measure(Constraints.fixed(widths[i % columns], heights[i / columns])) }
        layout(widths.sum(), heights.sum()) {
            var y = 0
            for (r in rows.indices) {
                var x = 0
                for (c in 0 until columns) {
                    placeables[r * columns + c].place(x, y)
                    x += widths[c]
                }
                y += heights[r]
            }
        }
    }
}

@Composable
private fun AlertTitle(alert: MdAlert, tone: Color) {
    val (icon, label) = when (alert) {
        MdAlert.Note -> Icons.Outlined.Info to R.string.md_alert_note
        MdAlert.Tip -> Icons.Outlined.Lightbulb to R.string.md_alert_tip
        MdAlert.Important -> Icons.Outlined.NewReleases to R.string.md_alert_important
        MdAlert.Warning -> Icons.Outlined.Warning to R.string.md_alert_warning
        MdAlert.Caution -> Icons.Outlined.ReportProblem to R.string.md_alert_caution
    }
    Row(verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
        Icon(icon, null, tint = tone, modifier = Modifier.size(18.dp))
        Text(stringResource(label), color = tone, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(start = 6.dp))
    }
}

/** A file's code block: coloured by the workspace when it has said how, sideways scrolling, with Copy. */
@Composable
fun FileCode(code: String, colours: List<List<Highlight>>?, error: Boolean = false) {
    val shed = LocalShed.current
    val context = LocalContext.current
    val text = remember(code, colours, shed) {
        buildAnnotatedString {
            code.split('\n').forEachIndexed { i, line ->
                if (i > 0) append("\n")
                append(highlightLine(line, colours?.getOrNull(i).orEmpty(), shed))
            }
        }
    }
    Box(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(6.dp))
            .background(shed.surface)
            .border(1.dp, if (error) shed.danger.copy(alpha = 0.5f) else shed.divider, RoundedCornerShape(6.dp)),
    ) {
        Text(
            text,
            fontFamily = Mono,
            fontSize = 13.sp,
            softWrap = false,
            modifier = Modifier.horizontalScroll(rememberScrollState()).padding(start = 10.dp, top = 10.dp, bottom = 10.dp, end = 44.dp),
        )
        IconButton(onClick = { copy(context, code) }, modifier = Modifier.align(androidx.compose.ui.Alignment.TopEnd)) {
            Icon(Icons.Default.ContentCopy, stringResource(R.string.copy), tint = shed.textDim)
        }
    }
}
