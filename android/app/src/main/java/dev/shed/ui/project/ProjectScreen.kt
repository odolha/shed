package dev.shed.ui.project

import androidx.annotation.StringRes
import androidx.compose.foundation.combinedClickable
import androidx.compose.material.icons.automirrored.filled.OpenInNew
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.UnfoldLess
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import dev.shed.ui.common.ChoiceMenu
import dev.shed.ui.common.ListScrollbar
import dev.shed.ui.common.LocalSnackbar
import dev.shed.ui.common.MenuChoice
import dev.shed.ui.logbook.copy
import kotlinx.coroutines.launch
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.InsertDriveFile
import androidx.compose.material.icons.filled.AccountTree
import androidx.compose.material.icons.filled.ChevronRight
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.TravelExplore
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.navigation.NavController
import dev.shed.R
import dev.shed.api.Bench
import dev.shed.api.Call
import dev.shed.api.Event
import dev.shed.api.FileContent
import dev.shed.api.FileKind
import dev.shed.api.FileMatch
import dev.shed.api.FolderEntry
import dev.shed.api.Highlight
import dev.shed.api.ProjectPath
import dev.shed.api.ProjectTab
import dev.shed.api.ProjectTopic
import dev.shed.api.QuickOpen
import dev.shed.api.Reply
import dev.shed.api.SearchHits
import dev.shed.api.SearchTopic
import dev.shed.api.Tab as ApiTab
import dev.shed.api.Topic
import dev.shed.net.SubEvent
import dev.shed.ui.LocalSession
import dev.shed.ui.Routes
import dev.shed.ui.common.EmptyNote
import dev.shed.ui.common.HSpace
import dev.shed.ui.common.Loading
import dev.shed.ui.common.PictureView
import dev.shed.ui.common.ShedScaffold
import dev.shed.ui.common.benchColor
import dev.shed.ui.common.charRange
import dev.shed.ui.common.textRange
import dev.shed.ui.common.textRanges
import dev.shed.ui.common.errorText
import dev.shed.ui.theme.LocalShed
import dev.shed.ui.theme.Mono
import dev.shed.ui.theme.ShedColors
import dev.shed.ui.workspaceState
import dev.shed.ui.ai.Markdown
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.outlined.Code
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import kotlinx.coroutines.delay

/** A project tab: its files as a tree, quick open, a file viewer, search in files; Git from the top bar. */
@Composable
fun ProjectScreen(nav: NavController, ws: String, bench: Bench, tab: ApiTab, project: ProjectTab) {
    var page by rememberSaveable { mutableIntStateOf(0) }
    var file by rememberSaveable { mutableStateOf<String?>(null) }
    var line by rememberSaveable { mutableIntStateOf(0) }
    var anchor by rememberSaveable { mutableStateOf<String?>(null) }
    var quickOpen by rememberSaveable { mutableStateOf(false) }
    val home = workspaceState(ws)?.home.orEmpty()
    BackHandler(enabled = file != null) { file = null }
    val session = LocalSession.current
    val context = LocalContext.current
    val snackbar = LocalSnackbar.current
    val scope = rememberCoroutineScope()
    val noApp = stringResource(R.string.download_no_app)
    val download: (String) -> Unit = { path -> Downloads.start(context, session.socket, DownloadKey(ws, tab.id, path)) }
    val openDone: (DownloadState.Done) -> Unit = { d ->
        if (!openDownloaded(context, d.uri, d.mediaType)) scope.launch { snackbar.showSnackbar(noApp) }
    }
    val refresh = remember { mutableIntStateOf(0) }
    LaunchedEffect(ws, tab.id) {
        session.socket.subscribe(ws, Topic.Project(ProjectTopic(tab.id))).collect {
            if (it is SubEvent.Data && it.event is Event.FilesChanged) refresh.intValue++
        }
    }

    ShedScaffold(
        title = file?.substringAfterLast('/') ?: tab.title,
        subtitle = file ?: dev.shed.ui.common.tildePath(project.root, home),
        accent = benchColor(bench.color),
        onBack = { if (file != null) file = null else nav.popBackStack() },
        actions = {
            file?.let { open ->
                IconButton(onClick = { download(open) }) { Icon(Icons.Default.Download, stringResource(R.string.download)) }
            }
            IconButton(onClick = { quickOpen = true }) { Icon(Icons.Default.Search, stringResource(R.string.project_quick_open)) }
            IconButton(onClick = { nav.navigate(Routes.git(ws, tab.id)) }) { Icon(Icons.Default.AccountTree, stringResource(R.string.git_title)) }
        },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding).consumeWindowInsets(padding).imePadding()) {
            val open = file
            if (open != null) {
              Box(Modifier.weight(1f)) {
                FileViewer(ws, tab.id, open, line, refresh.intValue, anchor, { download(open) }, openDone) { path, at ->
                    // A link in a Markdown file: another file, at a heading or a line (`#L12`).
                    val lineAt = at?.let { Regex("^L(\\d+)").find(it) }?.groupValues?.get(1)?.toIntOrNull()
                    file = path
                    if (lineAt != null && !Markdown.isMarkdown(path)) {
                        line = lineAt
                        anchor = null
                    } else {
                        line = 0
                        anchor = at
                    }
                }
              }
            } else {
                PrimaryTabRow(selectedTabIndex = page) {
                    Tab(page == 0, { page = 0 }, text = { Text(stringResource(R.string.project_files)) })
                    Tab(page == 1, { page = 1 }, text = { Text(stringResource(R.string.project_search)) })
                }
                Box(Modifier.weight(1f)) {
                    if (page == 0) {
                        FileTree(ws, tab.id, project.root, refresh.intValue, download) { file = it; line = 0; anchor = null }
                    } else {
                        SearchPage(ws, tab.id) { path, at -> file = path; line = at; anchor = null }
                    }
                }
            }
            DownloadRows(ws, tab.id, openDone)
        }
    }
    if (quickOpen) {
        QuickOpenDialog(ws, tab.id, onPick = { file = it; line = 0; anchor = null }, onDismiss = { quickOpen = false })
    }
}

private data class TreeRow(val path: String, val entry: FolderEntry, val depth: Int)

/** What a long press on a file or folder in the tree offers. */
enum class FileMenu(@StringRes override val label: Int) : MenuChoice {
    Open(R.string.open),
    Fold(R.string.project_fold),
    Download(R.string.download),
    CopyPath(R.string.project_copy_path),
    CopyRelative(R.string.project_copy_relative),
    ;

    override val icon: ImageVector get() = when (this) {
        Open -> Icons.AutoMirrored.Filled.OpenInNew
        Fold -> Icons.Default.UnfoldLess
        Download -> Icons.Default.Download
        CopyPath -> Icons.Default.ContentCopy
        CopyRelative -> Icons.Default.ContentCopy
    }
}

/** A file's menu (Open, Download, the paths); a folder's (Open or Fold, the paths: folders do not download). */
fun fileMenu(dir: Boolean, expanded: Boolean): List<FileMenu> =
    if (dir) listOf(if (expanded) FileMenu.Fold else FileMenu.Open, FileMenu.CopyPath, FileMenu.CopyRelative)
    else listOf(FileMenu.Open, FileMenu.Download, FileMenu.CopyPath, FileMenu.CopyRelative)

/** A project's file by its path inside the project, as the workspace has it. */
fun fullPath(root: String, path: String): String =
    if (path.isEmpty()) root else root.trimEnd('/') + "/" + path.trimStart('/')

@Composable
private fun FileTree(ws: String, tab: String, root: String, version: Int, onDownload: (String) -> Unit, onOpen: (String) -> Unit) {
    val session = LocalSession.current
    val shed = LocalShed.current
    val context = LocalContext.current
    val folders = remember { mutableStateMapOf<String, List<FolderEntry>>() }
    val expanded = remember { mutableStateListOf<String>() }
    var error by remember { mutableStateOf<String?>(null) }

    suspend fun load(path: String) {
        try {
            val reply = session.socket.call(ws, Call.ListFolder(ProjectPath(tab, path)))
            folders[path] = (reply as? Reply.Folder)?.content.orEmpty()
                .sortedWith(compareBy({ !it.dir }, { it.name.lowercase() }))
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            error = errorText(context, e)
        }
    }
    LaunchedEffect(version) {
        load("")
        for (path in expanded.toList()) load(path)
    }
    val haptics = LocalHapticFeedback.current
    val snackbar = LocalSnackbar.current
    val scope = rememberCoroutineScope()
    val copied = stringResource(R.string.copied)
    var menuFor by remember { mutableStateOf<String?>(null) }
    fun copyText(text: String) {
        copy(context, text)
        scope.launch { snackbar.showSnackbar(copied) }
    }
    val top = folders[""] ?: return if (error != null) EmptyNote(error!!) else Loading()
    val rows = buildList {
        fun walk(path: String, entries: List<FolderEntry>, depth: Int) {
            for (e in entries) {
                val child = if (path.isEmpty()) e.name else "$path/${e.name}"
                add(TreeRow(child, e, depth))
                if (e.dir && child in expanded) folders[child]?.let { walk(child, it, depth + 1) }
            }
        }
        walk("", top, 0)
    }
    val wanted = expanded.filter { it !in folders }
    LaunchedEffect(wanted) { for (path in wanted) load(path) }
    val listState = rememberLazyListState()
    fun toggle(row: TreeRow) {
        if (row.entry.dir) {
            if (row.path in expanded) expanded.remove(row.path) else expanded.add(row.path)
        } else {
            onOpen(row.path)
        }
    }
    Box(Modifier.fillMaxSize()) {
    LazyColumn(Modifier.fillMaxSize(), state = listState) {
        items(rows, key = { it.path }) { row ->
            Box {
            Row(
                Modifier
                    .fillMaxWidth()
                    .combinedClickable(
                        onLongClickLabel = stringResource(R.string.more),
                        onLongClick = {
                            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                            menuFor = row.path
                        },
                    ) { toggle(row) }
                    .padding(start = (12 + row.depth * 16).dp, end = 12.dp, top = 8.dp, bottom = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                val dim = row.entry.ignored == true
                if (row.entry.dir) {
                    Icon(if (row.path in expanded) Icons.Default.ExpandMore else Icons.Default.ChevronRight, null, tint = shed.textDim)
                    Icon(Icons.Default.Folder, null, tint = if (dim) shed.textDim else shed.accent)
                } else {
                    HSpace(24)
                    Icon(Icons.AutoMirrored.Filled.InsertDriveFile, null, tint = shed.textDim)
                }
                HSpace(8)
                Text(row.entry.name, color = if (dim) shed.textDim else shed.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            ChoiceMenu(menuFor == row.path, fileMenu(row.entry.dir, row.path in expanded), onDismiss = { menuFor = null }) {
                when (it) {
                    FileMenu.Open, FileMenu.Fold -> toggle(row)
                    FileMenu.Download -> onDownload(row.path)
                    FileMenu.CopyPath -> copyText(fullPath(root, row.path))
                    FileMenu.CopyRelative -> copyText(row.path)
                }
            }
            }
        }
    }
    ListScrollbar(listState, Modifier.align(Alignment.TopEnd))
    }
}

/** A code token's colour by its kind (`keyword`, `string`…), from the theme's palette. */
fun highlightStyle(kind: String, shed: ShedColors): SpanStyle = when (kind.substringBefore('.')) {
    "keyword" -> SpanStyle(color = shed.ansi[5])
    "string", "escape" -> SpanStyle(color = shed.ansi[2])
    "comment" -> SpanStyle(color = shed.textDim, fontStyle = FontStyle.Italic)
    "function", "method" -> SpanStyle(color = shed.ansi[4])
    "type", "constructor" -> SpanStyle(color = shed.ansi[3])
    "number", "constant", "boolean" -> SpanStyle(color = shed.accent)
    "property", "variable", "field" -> SpanStyle(color = shed.ansi[6])
    "operator", "punctuation" -> SpanStyle(color = shed.textDim)
    "tag" -> SpanStyle(color = shed.ansi[1])
    "attribute", "label" -> SpanStyle(color = shed.ansi[3])
    else -> SpanStyle()
}

/** A line of code with its highlights (UTF-16 ranges) coloured. */
fun highlightLine(text: String, highlights: List<Highlight>, shed: ShedColors): AnnotatedString = buildAnnotatedString {
    append(text)
    for (h in highlights) {
        val r = textRange(text, h.start.toInt(), h.end.toInt()) ?: continue
        addStyle(highlightStyle(h.kind, shed), r.first, r.last + 1)
    }
}

@Composable
private fun FileViewer(
    ws: String,
    tab: String,
    path: String,
    line: Int,
    version: Int,
    anchor: String?,
    onDownload: () -> Unit,
    onOpenDownload: (DownloadState.Done) -> Unit,
    onOpen: (String, String?) -> Unit,
) {
    val session = LocalSession.current
    val context = LocalContext.current
    val shed = LocalShed.current
    var content by remember(path) { mutableStateOf<FileContent?>(null) }
    var error by remember(path) { mutableStateOf<String?>(null) }
    LaunchedEffect(path, version) {
        try {
            content = (session.socket.call(ws, Call.ReadFile(ProjectPath(tab, path))) as? Reply.File)?.content
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            error = errorText(context, e)
        }
    }
    val c = content ?: return if (error != null) EmptyNote(error!!) else Loading()
    when (c.kind) {
        FileKind.Picture -> c.picture?.let { PictureView(it, Modifier.fillMaxWidth().padding(8.dp)) }
        FileKind.Binary, FileKind.TooLarge -> CannotShow(
            stringResource(if (c.kind == FileKind.Binary) R.string.project_binary else R.string.project_too_large),
            c.size.toLong(),
            DownloadKey(ws, tab, path),
            onDownload,
            onOpenDownload,
        )
        FileKind.Text -> Column(Modifier.fillMaxSize()) {
            val markdown = Markdown.isMarkdown(path)
            // A Markdown file: View (drawn) or its text, kept per file; a heading asked for shows in View.
            LaunchedEffect(path, anchor, line) {
                if (markdown && anchor != null) MdModes.setText(ws, tab, path, false)
                // A search hit's line shows in the text.
                else if (markdown && line > 0) MdModes.setText(ws, tab, path, true)
            }
            val asText = !markdown || MdModes.text(ws, tab, path)
            if (markdown) {
                SingleChoiceSegmentedButtonRow(Modifier.padding(horizontal = 12.dp, vertical = 6.dp).semantics { contentDescription = context.getString(R.string.md_mode) }) {
                    SegmentedButton(!asText, { MdModes.setText(ws, tab, path, false) }, SegmentedButtonDefaults.itemShape(0, 2), colors = SegmentedButtonDefaults.colors(activeContainerColor = shed.accent.copy(alpha = 0.18f), activeContentColor = shed.text, activeBorderColor = shed.divider, inactiveBorderColor = shed.divider), icon = {
                        Icon(Icons.Outlined.Visibility, null, Modifier.size(SegmentedButtonDefaults.IconSize))
                    }) { Text(stringResource(R.string.md_view)) }
                    SegmentedButton(asText, { MdModes.setText(ws, tab, path, true) }, SegmentedButtonDefaults.itemShape(1, 2), colors = SegmentedButtonDefaults.colors(activeContainerColor = shed.accent.copy(alpha = 0.18f), activeContentColor = shed.text, activeBorderColor = shed.divider, inactiveBorderColor = shed.divider), icon = {
                        Icon(Icons.Outlined.Code, null, Modifier.size(SegmentedButtonDefaults.IconSize))
                    }) { Text(stringResource(R.string.md_text)) }
                }
            }
            if (!asText) {
                MarkdownFileView(ws, tab, path, c.text.orEmpty(), version, anchor, onOpen)
                return@Column
            }
            val text = c.text.orEmpty()
            val highlights = c.highlights.orEmpty()
            val lines = remember(text, highlights, shed) {
                text.split('\n').mapIndexed { i, l -> highlightLine(l, highlights.getOrElse(i) { emptyList() }, shed) }
            }
            val list = rememberLazyListState()
            LaunchedEffect(line) { if (line > 0) list.scrollToItem((line - 4).coerceAtLeast(0)) }
            val scroll = rememberScrollState()
            val gutter = (lines.size.toString().length * 8 + 8).dp
            Box(Modifier.fillMaxSize()) {
            Box(Modifier.fillMaxSize().horizontalScroll(scroll)) {
                LazyColumn(state = list, modifier = Modifier.fillMaxSize()) {
                    itemsIndexed(lines) { i, l ->
                        Row(Modifier.padding(end = 16.dp)) {
                            Text(
                                (i + 1).toString(),
                                fontFamily = Mono,
                                fontSize = 12.sp,
                                color = if (i + 1 == line) shed.accent else shed.textDim,
                                modifier = Modifier.width(gutter).padding(start = 4.dp),
                            )
                            Text(l, fontFamily = Mono, fontSize = 12.sp, softWrap = false)
                        }
                    }
                }
            }
            ListScrollbar(list, Modifier.align(Alignment.TopEnd))
            }
        }
    }
}

@Composable
private fun QuickOpenDialog(ws: String, tab: String, onPick: (String) -> Unit, onDismiss: () -> Unit) {
    val session = LocalSession.current
    val shed = LocalShed.current
    var query by rememberSaveable { mutableStateOf("") }
    var matches by remember { mutableStateOf<List<FileMatch>>(emptyList()) }
    LaunchedEffect(query) {
        delay(150)
        matches = runCatching {
            (session.socket.call(ws, Call.QuickOpen(QuickOpen(tab, query, 50u))) as? Reply.Files)?.content.orEmpty()
        }.getOrDefault(emptyList())
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.project_quick_open)) },
        text = {
            Column {
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    singleLine = true,
                    placeholder = { Text(stringResource(R.string.project_quick_open_hint)) },
                    modifier = Modifier.fillMaxWidth(),
                )
                LazyColumn(Modifier.heightIn(max = 400.dp)) {
                    items(matches, key = { it.path }) { m ->
                        val label = buildAnnotatedString {
                            append(m.path)
                            for (hit in m.hits) {
                                val r = charRange(m.path, hit.toInt()) ?: continue
                                addStyle(SpanStyle(color = shed.accent, fontWeight = FontWeight.Bold), r.first, r.last + 1)
                            }
                        }
                        Text(
                            label,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.fillMaxWidth().clickable {
                                onDismiss()
                                onPick(m.path)
                            }.padding(vertical = 8.dp),
                        )
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun SearchPage(ws: String, tab: String, onOpen: (String, Int) -> Unit) {
    val session = LocalSession.current
    val shed = LocalShed.current
    var query by rememberSaveable { mutableStateOf("") }
    var regex by rememberSaveable { mutableStateOf(false) }
    var caseSensitive by rememberSaveable { mutableStateOf(false) }
    var word by rememberSaveable { mutableStateOf(false) }
    val results = remember { mutableStateListOf<SearchHits>() }
    var done by remember { mutableStateOf<String?>(null) }
    val doneText = stringResource(R.string.search_done)
    val truncText = stringResource(R.string.search_truncated)
    LaunchedEffect(query, regex, caseSensitive, word) {
        results.clear()
        done = null
        if (query.length < 2) return@LaunchedEffect
        delay(300)
        val topic = Topic.Search(SearchTopic(tab, query, regex, caseSensitive, word, null, null))
        session.socket.subscribe(ws, topic).collect { ev ->
            when (ev) {
                is SubEvent.Data -> when (val e = ev.event) {
                    is Event.SearchHits -> results.add(e.content)
                    is Event.SearchDone -> done = e.content.error ?: if (e.content.truncated == true) truncText else doneText
                    else -> {}
                }
                is SubEvent.Ended -> done = ev.error?.message ?: doneText
            }
        }
    }
    Column(Modifier.fillMaxSize()) {
        OutlinedTextField(
            value = query,
            onValueChange = { query = it },
            leadingIcon = { Icon(Icons.Default.TravelExplore, null) },
            placeholder = { Text(stringResource(R.string.search_hint)) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
        )
        Row(Modifier.padding(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(regex, { regex = !regex }, { Text(".*", fontFamily = Mono) })
            FilterChip(caseSensitive, { caseSensitive = !caseSensitive }, { Text("Aa") })
            FilterChip(word, { word = !word }, { Text(stringResource(R.string.search_word)) })
        }
        done?.let { Text(it, color = shed.textDim, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp)) }
        LazyColumn(Modifier.fillMaxSize()) {
            for (file in results) {
                item(key = "f-" + file.path) {
                    Text(file.path, fontWeight = FontWeight.Medium, color = shed.accent, modifier = Modifier.padding(start = 12.dp, top = 10.dp, end = 12.dp))
                }
                items(file.hits, key = { "h-" + file.path + ":" + it.line }) { hit ->
                    val text = hit.text.trimEnd()
                    val label = buildAnnotatedString {
                        append(text)
                        for (r in textRanges(text, hit.ranges)) {
                            addStyle(SpanStyle(background = shed.accent.copy(alpha = 0.3f)), r.first, r.last + 1)
                        }
                    }
                    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable { onOpen(file.path, hit.line.toInt()) }.padding(horizontal = 12.dp, vertical = 8.dp)) {
                        Text(hit.line.toString(), fontFamily = Mono, fontSize = 12.sp, color = shed.textDim, modifier = Modifier.width(44.dp))
                        Text(label, fontFamily = Mono, fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis, color = Color.Unspecified)
                    }
                }
            }
        }
    }
}
