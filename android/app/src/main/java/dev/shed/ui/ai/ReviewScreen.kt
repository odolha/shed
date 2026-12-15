package dev.shed.ui.ai

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.automirrored.filled.HelpOutline
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.ui.text.input.ImeAction
import dev.shed.api.AiAsk
import dev.shed.api.AiAskAbout
import dev.shed.api.AskTurn
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.AutoAwesome
import androidx.compose.material.icons.filled.ChevronRight
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.UnfoldLess
import androidx.compose.material.icons.filled.UnfoldMore
import androidx.compose.material3.DropdownMenu
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import dev.shed.api.DiffLineKind
import dev.shed.ui.bench.MenuItem
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.navigation.NavController
import dev.shed.R
import dev.shed.api.AiExplain
import dev.shed.api.AiSetViewed
import dev.shed.api.Call
import dev.shed.api.ErrorCode
import dev.shed.api.Reply
import dev.shed.api.Review
import dev.shed.api.ReviewChange
import dev.shed.api.ReviewRepo
import dev.shed.api.TabKind
import dev.shed.api.TabOnly
import dev.shed.net.ApiException
import dev.shed.ui.LocalSession
import dev.shed.ui.canChange
import dev.shed.ui.common.DiffView
import dev.shed.ui.common.EmptyNote
import dev.shed.ui.common.HSpace
import dev.shed.ui.common.Loading
import dev.shed.ui.common.LocalSnackbar
import dev.shed.ui.common.ShedScaffold
import dev.shed.ui.common.errorText
import dev.shed.ui.common.findTab
import dev.shed.ui.common.tildePath
import dev.shed.ui.git.statusColor
import dev.shed.ui.theme.LocalShed
import dev.shed.ui.theme.Mono
import dev.shed.ui.workspaceState
import kotlinx.coroutines.launch

/** What Claude changed, on a screen of its own (the AI tab shows it in place, under Review). */
@Composable
fun ReviewScreen(nav: NavController, ws: String, tab: String) {
    ShedScaffold(title = stringResource(R.string.ai_review), onBack = { nav.popBackStack() }) { padding ->
        ReviewPanel(ws, tab, Modifier.padding(padding))
    }
}

/**
 * What Claude changed in the tab's repositories (and elsewhere): diffs,
 * Viewed marks, explanations, and Ask: a side conversation about a
 * change's file or all of them. Files that changed meanwhile, not by the
 * session, are a group of their own under each repository, closed at first
 * and not counted. [onCount] hears how many changes (of the session's own)
 * there are each time it is read.
 */
@Composable
fun ReviewPanel(ws: String, tab: String, modifier: Modifier = Modifier, onCount: (Int) -> Unit = {}) {
    val session = LocalSession.current
    val context = LocalContext.current
    val shed = LocalShed.current
    val snackbar = LocalSnackbar.current
    val scope = rememberCoroutineScope()
    val home = workspaceState(ws)?.home.orEmpty()
    // Fenced: a change outside the tab's folders came through a grant, or past the fence.
    val fenced = (workspaceState(ws)?.findTab(tab)?.second?.kind as? TabKind.Ai)?.content?.fence == true
    val canChange = canChange(ws)
    var refresh by remember { mutableIntStateOf(0) }
    var review by remember { mutableStateOf<Review?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    val open = remember { mutableStateMapOf<String, Boolean>() }
    val explained = remember { mutableStateMapOf<String, String>() }
    val explaining = remember { mutableStateMapOf<String, Boolean>() }
    // The side conversation open: a change's key, ALL, or none.
    var asking by remember { mutableStateOf<String?>(null) }
    // Repositories closed (by root), remembered while the app runs.
    var closed by remember(ws, tab) { mutableStateOf(ReviewClosed.of(ws, tab)) }
    fun setClosed(roots: Set<String>) {
        closed = roots
        ReviewClosed.set(ws, tab, roots)
    }
    // Repositories whose changes made meanwhile are shown (closed at first).
    var meanwhileOpen by remember(ws, tab) { mutableStateOf(emptySet<String>()) }
    var menu by remember { mutableStateOf(false) }
    val unsupported = stringResource(R.string.review_explain_unsupported)

    LaunchedEffect(refresh) {
        try {
            val r = (session.socket.call(ws, Call.AiReview(TabOnly(tab)), 60_000) as? Reply.Review)?.content
            review = r
            error = null
            if (r != null) onCount(r.repos.sumOf { own(it).size })
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            error = errorText(context, e)
        }
    }

    fun explain(keys: List<String>) {
        keys.forEach { explaining[it] = true }
        scope.launch {
            try {
                val reply = session.socket.call(ws, Call.AiExplain(AiExplain(tab, keys)), 180_000)
                (reply as? Reply.Explained)?.content?.forEach { explained[it.key] = it.text }
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                snackbar.showSnackbar(if (e is ApiException && e.code == ErrorCode.Unsupported) unsupported else errorText(context, e))
            } finally {
                keys.forEach { explaining.remove(it) }
            }
        }
    }

    fun setViewed(change: ReviewChange, viewed: Boolean) {
        scope.launch {
            try {
                session.socket.call(ws, Call.AiSetViewed(AiSetViewed(tab, change.key, viewed)))
                refresh++
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                snackbar.showSnackbar(errorText(context, e))
            }
        }
    }

    // The session's own changes (not those made meanwhile).
    val all = review?.repos.orEmpty().flatMap { own(it) }
    // A change: Viewed, its path and layer, Explain and Ask; tapped, its diff.
    val changeItem: @Composable (ReviewChange) -> Unit = { change ->
        Column {
            Row(
                Modifier.fillMaxWidth().clickable { open[change.key] = open[change.key] != true }.padding(start = 4.dp, end = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Checkbox(change.viewed, if (canChange) ({ setViewed(change, it) }) else null)
                Text(change.status, fontFamily = Mono, color = statusColor(change.status), modifier = Modifier.width(18.dp))
                Column(Modifier.weight(1f).padding(vertical = 8.dp)) {
                    Text(change.path, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(layerName(change.layer), color = shed.textDim, style = MaterialTheme.typography.bodySmall)
                }
                if (canChange) {
                    TextButton(enabled = explaining[change.key] != true, onClick = { explain(listOf(change.key)) }) {
                        Text(stringResource(if (explaining[change.key] == true) R.string.review_explaining else R.string.review_explain))
                    }
                }
                val asked = change.thread.orEmpty().size
                if (canChange || asked > 0) {
                    TextButton(onClick = { asking = if (asking == change.key) null else change.key }) {
                        Text(if (asked > 0) stringResource(R.string.ask_n, asked) else stringResource(R.string.ask))
                    }
                }
            }
            if (asking == change.key) {
                AskThread(ws, tab, change.key, change.path, change.thread.orEmpty(), canChange, onChanged = { refresh++ }) { asking = null }
            }
            (explained[change.key] ?: change.explanation)?.let {
                Column(
                    Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp)
                        .background(shed.accent.copy(alpha = 0.08f)).padding(10.dp),
                ) {
                    Text(stringResource(R.string.review_why), color = shed.accent, style = MaterialTheme.typography.labelSmall)
                    MarkdownView(it)
                }
            }
            if (open[change.key] == true) DiffView(change.diff)
        }

    }
    Column(modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                if (all.isNotEmpty()) stringResource(R.string.review_viewed, all.count { it.viewed }, all.size) else "",
                color = shed.textDim,
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.weight(1f),
            )
            if (canChange && all.isNotEmpty()) {
                TextButton(onClick = { explain(all.map { it.key }) }) {
                    Icon(Icons.Default.AutoAwesome, null)
                    HSpace(4)
                    Text(stringResource(R.string.review_explain_all))
                }
            }
            if (all.isNotEmpty() && (canChange || review?.thread.orEmpty().isNotEmpty())) {
                TextButton(onClick = { asking = if (asking == ALL) null else ALL }) {
                    Icon(Icons.AutoMirrored.Filled.HelpOutline, null)
                    HSpace(4)
                    Text(stringResource(R.string.ask_all))
                }
            }
            // Refresh, Collapse All and Expand All, in the menu (the count keeps its line).
            Box {
                IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, stringResource(R.string.review_more)) }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    MenuItem(Icons.Default.Refresh, stringResource(R.string.refresh)) {
                        menu = false
                        refresh++
                    }
                    if (review?.repos.orEmpty().isNotEmpty()) {
                        MenuItem(Icons.Default.UnfoldLess, stringResource(R.string.review_collapse_all)) {
                            menu = false
                            setClosed(review?.repos.orEmpty().map { it.root }.toSet())
                        }
                        MenuItem(Icons.Default.UnfoldMore, stringResource(R.string.review_expand_all)) {
                            menu = false
                            setClosed(emptySet())
                        }
                    }
                }
            }
        }
        val r = review
        // Without a snapshot from the session's start, less is shown: said so.
        fallbackNote(r?.fallback)?.let {
            Text(it, color = shed.textDim, style = MaterialTheme.typography.bodySmall, modifier = Modifier.fillMaxWidth().background(shed.accent.copy(alpha = 0.06f)).padding(horizontal = 16.dp, vertical = 6.dp))
        }
        when {
            r == null && error != null -> EmptyNote(error!!)
            r == null -> Loading()
            r.repos.all { it.changes.isEmpty() } -> EmptyNote(stringResource(R.string.review_none))
            else -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 32.dp)) {
                if (asking == ALL) {
                    item(key = "ask-all") {
                        AskThread(ws, tab, null, stringResource(R.string.ask_all_changes), r.thread.orEmpty(), canChange, onChanged = { refresh++ }) { asking = null }
                    }
                }
                for (repo in r.repos) {
                    if (repo.changes.isEmpty()) continue
                    val shut = repo.root in closed
                    item(key = "repo-" + repo.root) {
                        RepoRow(repo, home, shut, fenced) { setClosed(if (shut) closed - repo.root else closed + repo.root) }
                    }
                    if (shut) continue
                    items(own(repo), key = { it.key }) { change -> changeItem(change) }
                    val others = meanwhile(repo)
                    if (others.isNotEmpty()) {
                        val shown = repo.root in meanwhileOpen
                        item(key = "meanwhile-" + repo.root) {
                            MeanwhileRow(r.commands == true, others.size, shown) {
                                meanwhileOpen = if (shown) meanwhileOpen - repo.root else meanwhileOpen + repo.root
                            }
                        }
                        if (shown) items(others, key = { it.key }) { change -> changeItem(change) }
                    }
                }
            }
        }
    }
}

/** What the thread about all the changes is open as. */
private const val ALL = ""

/**
 * A side conversation about a change's file ([about], its key) or all the
 * changes (`null`): its questions and answers, and a field to ask more. A
 * copy of the session on the workspace answers; [onChanged] reads the
 * review again (the thread comes with it).
 */
@Composable
private fun AskThread(ws: String, tab: String, about: String?, label: String, turns: List<AskTurn>, canChange: Boolean, onChanged: () -> Unit, onClose: () -> Unit) {
    val session = LocalSession.current
    val context = LocalContext.current
    val shed = LocalShed.current
    val scope = rememberCoroutineScope()
    var text by remember(about) { mutableStateOf("") }
    var pending by remember(about) { mutableStateOf<String?>(null) }
    var answered by remember(about) { mutableStateOf<List<AskTurn>>(emptyList()) }
    var error by remember(about) { mutableStateOf<String?>(null) }
    var clearing by remember { mutableStateOf(false) }
    val unsupported = stringResource(R.string.ask_unsupported)
    // Answers here at once, until the review read again has them.
    val shown = turns + answered.filter { it !in turns }

    fun ask() {
        val question = text.trim()
        if (question.isEmpty() || pending != null) return
        pending = question
        error = null
        text = ""
        scope.launch {
            try {
                val reply = session.socket.call(ws, Call.AiAsk(AiAsk(tab, about, question)), 300_000)
                (reply as? Reply.Text)?.content?.let { answered = answered + AskTurn(question, it) }
                onChanged()
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                error = if (e is ApiException && e.code == ErrorCode.Unsupported) unsupported else errorText(context, e)
                text = question
            } finally {
                pending = null
            }
        }
    }

    Column(
        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp)
            .background(shed.accent.copy(alpha = 0.06f)).padding(10.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.ask_about, label), color = shed.accent, style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            if (canChange && shown.isNotEmpty() && pending == null) {
                TextButton(onClick = { clearing = true }, colors = ButtonDefaults.textButtonColors(contentColor = shed.danger)) { Text(stringResource(R.string.ask_clear)) }
            }
            IconButton(onClick = onClose) { Icon(Icons.Default.Close, stringResource(R.string.close)) }
        }
        if (shown.isEmpty() && pending == null) {
            Text(stringResource(R.string.ask_intro), color = shed.textDim, style = MaterialTheme.typography.bodySmall)
        }
        for (turn in shown) {
            Text(turn.question, Modifier.background(shed.accent.copy(alpha = 0.12f)).padding(horizontal = 8.dp, vertical = 4.dp))
            MarkdownView(turn.answer)
        }
        pending?.let {
            Text(it, Modifier.background(shed.accent.copy(alpha = 0.12f)).padding(horizontal = 8.dp, vertical = 4.dp))
            Text(stringResource(R.string.ask_thinking), color = shed.textDim)
        }
        error?.let { Text(it, color = shed.danger, style = MaterialTheme.typography.bodySmall) }
        if (canChange) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(
                    text,
                    { text = it },
                    Modifier.weight(1f),
                    enabled = pending == null,
                    placeholder = { Text(stringResource(R.string.ask_placeholder)) },
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                    keyboardActions = KeyboardActions(onSend = { ask() }),
                    singleLine = true,
                )
                TextButton(enabled = pending == null && text.isNotBlank(), onClick = { ask() }) { Text(stringResource(R.string.ask)) }
            }
        }
    }
    if (clearing) {
        AlertDialog(
            onDismissRequest = { clearing = false },
            title = { Text(stringResource(R.string.ask_clear_title)) },
            text = { Text(stringResource(R.string.ask_clear_text)) },
            confirmButton = {
                TextButton(
                    onClick = {
                        clearing = false
                        scope.launch {
                            try {
                                session.socket.call(ws, Call.AiForgetAsked(AiAskAbout(tab, about)))
                                answered = emptyList()
                                onChanged()
                            } catch (e: Exception) {
                                if (e is kotlinx.coroutines.CancellationException) throw e
                                error = errorText(context, e)
                            }
                        }
                    },
                    colors = ButtonDefaults.textButtonColors(contentColor = shed.danger),
                ) { Text(stringResource(R.string.ask_clear_ok)) }
            },
            dismissButton = { TextButton(onClick = { clearing = false }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

@Composable
private fun layerName(layer: String): String = when (layer) {
    "uncommitted" -> stringResource(R.string.review_uncommitted)
    "staged" -> stringResource(R.string.review_staged)
    "file" -> stringResource(R.string.review_as_it_is)
    else -> stringResource(R.string.review_in_commit, layer.take(8))
}

/** A repository's changes made by the session… */
internal fun own(repo: ReviewRepo): List<ReviewChange> = repo.changes.filter { it.meanwhile != true }

/** …and those made meanwhile, not by it. */
internal fun meanwhile(repo: ReviewRepo): List<ReviewChange> = repo.changes.filter { it.meanwhile == true }

/** Why only the files Claude edited are shown, when they are. */
@Composable
private fun fallbackNote(fallback: String?): String? = when (fallback) {
    "older" -> stringResource(R.string.review_fallback_older)
    "missing" -> stringResource(R.string.review_fallback_missing)
    "pending" -> stringResource(R.string.review_fallback_pending)
    else -> null
}

/**
 * A repository's group of changes made meanwhile, not by the session (by
 * its commands, maybe, when it ran some): tapped, it opens or closes.
 */
@Composable
private fun MeanwhileRow(commands: Boolean, count: Int, open: Boolean, onToggle: () -> Unit) {
    val shed = LocalShed.current
    val state = stringResource(if (open) R.string.review_open else R.string.review_closed)
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onToggle).padding(start = 20.dp, end = 16.dp, top = 8.dp, bottom = 8.dp).semantics { stateDescription = state },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(if (open) Icons.Default.ExpandMore else Icons.Default.ChevronRight, null, tint = shed.textDim, modifier = Modifier.size(18.dp))
        HSpace(4)
        Text(
            stringResource(if (commands) R.string.review_meanwhile_command else R.string.review_meanwhile),
            color = shed.textDim,
            fontStyle = FontStyle.Italic,
            style = MaterialTheme.typography.bodySmall,
            modifier = Modifier.weight(1f),
        )
        Text(count.toString(), color = shed.textDim, style = MaterialTheme.typography.bodySmall)
    }
}

/** Repositories closed in each tab's review (by root), while the app runs. */
internal object ReviewClosed {
    private val kept = HashMap<String, Set<String>>()

    fun of(ws: String, tab: String): Set<String> = synchronized(kept) { kept["$ws/$tab"].orEmpty() }

    fun set(ws: String, tab: String, roots: Set<String>) = synchronized(kept) { kept["$ws/$tab"] = roots }

    fun clear() = synchronized(kept) { kept.clear() }
}

/** A repository's changes, lines added and removed, and how many are viewed. */
internal data class RepoCounts(val changes: Int, val added: Int, val removed: Int, val viewed: Int)

internal fun repoCounts(repo: ReviewRepo): RepoCounts {
    // The session's own: not those made meanwhile. Files outside Git have
    // nothing they are compared with.
    val mine = own(repo)
    val lines = if (repo.plain == true) emptyList() else mine.flatMap { c -> c.diff.hunks.flatMap { it.lines } }
    return RepoCounts(mine.size, lines.count { it.kind == DiffLineKind.Added }, lines.count { it.kind == DiffLineKind.Removed }, mine.count { it.viewed })
}

/**
 * A repository's row: tapped, it closes (its changes hidden, its numbers
 * still shown) or opens. Its name, where it is, whether it is outside the
 * tab's folders or Git, lines added and removed, and how many are viewed.
 */
@Composable
private fun RepoRow(repo: ReviewRepo, home: String, closed: Boolean, fenced: Boolean, onToggle: () -> Unit) {
    val shed = LocalShed.current
    val n = repoCounts(repo)
    val notes = listOfNotNull(
        stringResource(if (fenced) R.string.review_outside_fence else R.string.review_outside).takeIf { repo.outside == true },
        stringResource(R.string.review_not_git).takeIf { repo.plain == true },
    )
    val state = stringResource(if (closed) R.string.review_closed else R.string.review_open)
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onToggle).padding(start = 8.dp, end = 16.dp, top = 12.dp, bottom = 4.dp).semantics { stateDescription = state },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(if (closed) Icons.Default.ChevronRight else Icons.Default.ExpandMore, null, tint = shed.textDim, modifier = Modifier.size(20.dp))
        HSpace(4)
        Column(Modifier.weight(1f)) {
            Text(repo.root.trimEnd('/').substringAfterLast('/'), fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                (listOf(tildePath(repo.root, home)) + notes).joinToString(" · "),
                color = shed.textDim,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        HSpace(8)
        if (n.added > 0) Text("+${n.added}", color = shed.added, style = MaterialTheme.typography.bodySmall)
        if (n.removed > 0) {
            HSpace(4)
            Text("−${n.removed}", color = shed.removed, style = MaterialTheme.typography.bodySmall)
        }
        HSpace(8)
        Text(
            stringResource(R.string.review_viewed_short, n.viewed, n.changes),
            color = if (n.changes > 0 && n.viewed == n.changes) shed.accent else shed.textDim,
            style = MaterialTheme.typography.bodySmall,
        )
    }
}
