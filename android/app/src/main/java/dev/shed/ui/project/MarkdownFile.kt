package dev.shed.ui.project

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateMap
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.shed.R
import dev.shed.api.Call
import dev.shed.api.CodeBlock
import dev.shed.api.Highlight
import dev.shed.api.HighlightCode
import dev.shed.api.MarkdownColors
import dev.shed.api.MarkdownPictureKind
import dev.shed.api.ProjectPath
import dev.shed.api.RenderMarkdownPicture
import dev.shed.api.Reply
import dev.shed.ui.LocalSession
import dev.shed.ui.ai.Block
import dev.shed.ui.ai.FileCode
import dev.shed.ui.ai.Markdown
import dev.shed.ui.ai.MdBlock
import dev.shed.ui.ai.MdFileHost
import dev.shed.ui.ai.MdLinks
import dev.shed.ui.ai.MdStyle
import dev.shed.ui.common.ListScrollbar
import dev.shed.ui.common.decodePicture
import dev.shed.ui.common.errorText
import dev.shed.ui.theme.LocalShed
import dev.shed.ui.theme.Mono
import dev.shed.ui.theme.ShedColors
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlin.math.ceil
import kotlin.math.roundToInt

/** A drawing the workspace made, or why it could not. */
sealed interface Drawn {
    data class Done(val bitmap: ImageBitmap, val width: Float, val height: Float) : Drawn
    data class Failed(val why: String) : Drawn
}

/** Drawings and code colours, by what they are made from, kept while the app runs (the newest). */
object MdCache {
    private fun <V> lru(max: Int) = object : LinkedHashMap<String, V>(64, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, V>?) = size > max
    }

    val drawings: MutableMap<String, Drawn> = java.util.Collections.synchronizedMap(lru(120))
    val colours: MutableMap<String, List<List<Highlight>>> = java.util.Collections.synchronizedMap(lru(400))

    fun codeKey(lang: String, code: String) = "$lang\u0000$code"
}

/** Each Markdown file's mode (View or its text), while the app runs. */
object MdModes {
    private val modes = mutableStateMapOf<String, Boolean>()
    fun text(ws: String, tab: String, path: String): Boolean = modes["$ws\n$tab\n$path"] ?: false
    fun setText(ws: String, tab: String, path: String, text: Boolean) {
        modes["$ws\n$tab\n$path"] = text
    }
}

/** Widths in steps, as the workspace rounds them. */
fun widthStep(dp: Float): Int = (ceil(dp / 160f).toInt() * 160).coerceIn(160, 2048)

private fun hex(c: androidx.compose.ui.graphics.Color) = String.format("#%06x", c.toArgb() and 0xFFFFFF)

/** The project's Markdown file [path] (from its folder) in its View; [onOpen] opens another of its files at an anchor. */
@Composable
fun MarkdownFileView(ws: String, tab: String, path: String, text: String, version: Int, anchor: String?, onOpen: (String, String?) -> Unit) {
    val shed = LocalShed.current
    val session = LocalSession.current
    val style = remember(shed) {
        MdStyle(
            code = SpanStyle(fontFamily = Mono, background = shed.text.copy(alpha = 0.09f), fontSize = 14.sp),
            link = SpanStyle(color = shed.accent, textDecoration = TextDecoration.Underline),
            math = SpanStyle(fontFamily = Mono, fontStyle = FontStyle.Italic, background = shed.text.copy(alpha = 0.09f), fontSize = 14.sp),
        )
    }
    val blocks = remember(text, path, style) { Markdown.parseDoc(text, path, style) }
    // Where each anchor is: the top-level block holding it.
    val anchors = remember(blocks) {
        val at = HashMap<String, Int>()
        fun walk(bs: List<MdBlock>, top: Int) {
            for (b in bs) when (b) {
                is MdBlock.Heading -> at.putIfAbsent(b.anchor, top)
                is MdBlock.Quote -> walk(b.blocks, top)
                is MdBlock.ListBlock -> b.items.forEach { walk(it, top) }
                is MdBlock.Footnotes -> b.items.forEach { at.putIfAbsent(it.anchor, top) }
                else -> {}
            }
        }
        blocks.forEachIndexed { i, b -> walk(listOf(b), i) }
        at
    }
    val list = rememberLazyListState()
    val scope = rememberCoroutineScope()
    fun scrollTo(a: String) {
        val i = anchors[a] ?: anchors[a.lowercase()] ?: return
        scope.launch { list.animateScrollToItem(i) }
    }
    LaunchedEffect(anchor, anchors) { anchor?.let { a -> (anchors[a] ?: anchors[a.lowercase()])?.let { list.scrollToItem(it) } } }

    // The code blocks' colours, all those missing in one call.
    val colours = remember(ws, tab) { mutableStateMapOf<String, List<List<Highlight>>>() }
    LaunchedEffect(ws, tab, blocks) {
        val code = LinkedHashMap<String, CodeBlock>()
        fun walk(bs: List<MdBlock>) {
            for (b in bs) when (b) {
                is MdBlock.Code -> if (b.lang.isNotEmpty() && b.code.length < 256 * 1024) {
                    val key = MdCache.codeKey(b.lang, b.code)
                    val kept = MdCache.colours[key]
                    if (kept != null) colours[key] = kept else code[key] = CodeBlock(b.lang, b.code)
                }
                is MdBlock.Quote -> walk(b.blocks)
                is MdBlock.ListBlock -> b.items.forEach { walk(it) }
                else -> {}
            }
        }
        walk(blocks)
        if (code.isEmpty()) return@LaunchedEffect
        val asked = code.entries.take(200)
        val got = try {
            (session.socket.call(ws, Call.HighlightCode(HighlightCode(tab, asked.map { it.value }))) as? Reply.CodeHighlights)?.content
        } catch (e: Exception) {
            if (e is CancellationException) throw e
            null // an older workspace, or offline: the code stays plain
        }
        asked.forEachIndexed { i, (key, _) ->
            val c = got?.getOrNull(i).orEmpty()
            MdCache.colours[key] = c
            colours[key] = c
        }
    }
    val pictures = remember(ws, tab, version) { mutableStateMapOf<String, Pic>() }
    val host = remember(ws, tab, version, colours, pictures) { FileHost(ws, tab, version, colours, pictures) }

    val outer = LocalUriHandler.current
    val links = remember(outer, anchors) {
        object : UriHandler {
            override fun openUri(uri: String) {
                val file = MdLinks.file(uri)
                when {
                    uri.startsWith("#") -> scrollTo(uri.drop(1))
                    file != null -> onOpen(file.first, file.second)
                    MdLinks.isWeb(uri) -> runCatching { outer.openUri(uri) }
                }
            }
        }
    }
    CompositionLocalProvider(LocalUriHandler provides links) {
        Box(Modifier.fillMaxSize()) {
            LazyColumn(
                state = list,
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 32.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                itemsIndexed(blocks) { _, block ->
                    SelectionContainer { Block(block, host) }
                }
            }
            ListScrollbar(list, Modifier.align(Alignment.TopEnd))
        }
    }
}

/** A picture of the project's, as read. */
sealed interface Pic {
    data class Done(val bitmap: ImageBitmap) : Pic
    data class Failed(val why: String) : Pic
}

private class FileHost(
    val ws: String,
    val tab: String,
    val version: Int,
    val colours: SnapshotStateMap<String, List<List<Highlight>>>,
    val pictures: SnapshotStateMap<String, Pic>,
) : MdFileHost {
    @Composable
    override fun Picture(block: MdBlock.Image) = PictureBlock(ws, tab, block, pictures)

    @Composable
    override fun Drawing(kind: MarkdownPictureKind, source: String) = DrawingBlock(ws, tab, kind, source)

    override fun codeColours(lang: String, code: String): List<List<Highlight>>? = colours[MdCache.codeKey(lang, code)]
}

@Composable
private fun PictureBlock(ws: String, tab: String, block: MdBlock.Image, pictures: SnapshotStateMap<String, Pic>) {
    val shed = LocalShed.current
    val session = LocalSession.current
    val context = LocalContext.current
    val path = block.path
    if (path != null) {
        LaunchedEffect(path, pictures) {
            if (path in pictures) return@LaunchedEffect
            pictures[path] = try {
                val f = (session.socket.call(ws, Call.ReadFile(ProjectPath(tab, path))) as? Reply.File)?.content
                f?.picture?.let(::decodePicture)?.let { Pic.Done(it) } ?: Pic.Failed(context.getString(R.string.md_outside))
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                Pic.Failed(errorText(context, e))
            }
        }
    }
    val pic = path?.let { pictures[it] }
    if (pic is Pic.Done) {
        val uri = LocalUriHandler.current
        var full by remember { mutableStateOf(false) }
        val density = LocalDensity.current.density
        val natural = pic.bitmap.width / density
        Box(Modifier.fillMaxWidth()) {
            Image(
                pic.bitmap,
                block.alt.ifEmpty { null },
                contentScale = ContentScale.Fit,
                modifier = Modifier
                    .width(natural.dp)
                    .aspectRatio(pic.bitmap.width.toFloat() / pic.bitmap.height.coerceAtLeast(1))
                    .clickable(role = Role.Image, onClickLabel = stringResource(R.string.md_full_size)) {
                        val link = block.link
                        if (link != null) uri.openUri(link) else full = true
                    },
            )
        }
        if (full) FullSize(pic.bitmap, natural, pic.bitmap.height / density) { full = false }
    } else {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Outlined.Image, null, tint = shed.textDim, modifier = Modifier.size(18.dp))
            Text(
                block.alt.ifEmpty { block.url } + ((pic as? Pic.Failed)?.let { " (${it.why})" } ?: if (path == null) " (${stringResource(R.string.md_outside)})" else ""),
                color = shed.textDim,
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.padding(start = 6.dp),
            )
        }
    }
}

/** What a drawing is kept by: everything that makes it look different. */
fun drawingKey(kind: MarkdownPictureKind, source: String, width: Int, scale: Float, shed: ShedColors): String =
    listOf(kind.string, width, scale, shed.dark, hex(shed.text), hex(shed.background), hex(shed.accent), source).joinToString("\u0000")

@Composable
private fun DrawingBlock(ws: String, tab: String, kind: MarkdownPictureKind, source: String) {
    val shed = LocalShed.current
    val session = LocalSession.current
    val context = LocalContext.current
    val density = LocalDensity.current.density
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val width = widthStep(maxWidth.value)
        val scale = ((density * 2).roundToInt() / 2f).coerceIn(1f, 4f)
        val key = drawingKey(kind, source, width, scale, shed)
        var drawn by remember(key) { mutableStateOf(MdCache.drawings[key]) }
        LaunchedEffect(key) {
            if (drawn != null) return@LaunchedEffect
            val colors = MarkdownColors(hex(shed.text), hex(shed.background), hex(shed.accent))
            val made = try {
                val p = (session.socket.call(ws, Call.RenderMarkdownPicture(RenderMarkdownPicture(tab, kind, source, shed.dark, colors, width.toUInt(), scale))) as? Reply.MarkdownPicture)?.content
                val bitmap = p?.picture?.let(::decodePicture)
                if (p != null && bitmap != null) Drawn.Done(bitmap, p.width, p.height) else Drawn.Failed(context.getString(R.string.md_outside))
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                Drawn.Failed(errorText(context, e).lineSequence().firstOrNull().orEmpty())
            }
            MdCache.drawings[key] = made
            drawn = made
        }
        when (val d = drawn) {
            is Drawn.Done -> DrawnPicture(d, kind, source)
            is Drawn.Failed -> Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                FileCode(source, null, error = true)
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Outlined.ErrorOutline, null, tint = shed.danger, modifier = Modifier.size(16.dp))
                    Text(
                        stringResource(if (kind == MarkdownPictureKind.Math) R.string.md_math_failed else R.string.md_diagram_failed, d.why),
                        color = shed.danger,
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.padding(start = 4.dp),
                    )
                }
            }
            null -> Text(
                stringResource(if (kind == MarkdownPictureKind.Math) R.string.md_setting_math else R.string.md_drawing),
                color = shed.textDim,
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.padding(vertical = 8.dp),
            )
        }
    }
}

@Composable
private fun DrawnPicture(d: Drawn.Done, kind: MarkdownPictureKind, source: String) {
    val shed = LocalShed.current
    var full by remember { mutableStateOf(false) }
    val diagram = kind != MarkdownPictureKind.Math
    Box(
        Modifier
            .fillMaxWidth()
            .then(if (diagram) Modifier.clip(RoundedCornerShape(6.dp)).border(1.dp, shed.divider, RoundedCornerShape(6.dp)).padding(8.dp) else Modifier),
        contentAlignment = Alignment.Center,
    ) {
        Image(
            d.bitmap,
            if (diagram) stringResource(R.string.md_diagram) else source,
            contentScale = ContentScale.Fit,
            modifier = Modifier
                .width(d.width.dp)
                .aspectRatio(d.width / d.height.coerceAtLeast(1f))
                .clickable(role = Role.Image, onClickLabel = stringResource(R.string.md_full_size)) { full = true },
        )
    }
    if (full) FullSize(d.bitmap, d.width, d.height) { full = false }
}

/** A picture at its own size, scrolling both ways; a tap closes it. */
@Composable
private fun FullSize(bitmap: ImageBitmap, width: Float, height: Float, onDismiss: () -> Unit) {
    val shed = LocalShed.current
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Box(
            Modifier
                .fillMaxSize()
                .background(shed.background)
                .clickable(onClick = onDismiss)
                .horizontalScroll(rememberScrollState())
                .verticalScroll(rememberScrollState())
                .padding(16.dp),
        ) {
            Image(bitmap, null, modifier = Modifier.size(width.dp, height.dp))
        }
    }
}
