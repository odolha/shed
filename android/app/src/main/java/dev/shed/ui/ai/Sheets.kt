package dev.shed.ui.ai

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.filled.FindInPage
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.IconToggleButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import dev.shed.api.AiFound
import dev.shed.api.AiFoundHit
import dev.shed.api.AiSearch
import dev.shed.api.Reply
import dev.shed.ui.common.errorText
import dev.shed.ui.common.textRanges
import kotlinx.coroutines.delay
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.SubdirectoryArrowRight
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.EditNote
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.shed.R
import dev.shed.api.AiDeleteSession
import dev.shed.api.AiDraft
import dev.shed.api.AiOpenSession
import dev.shed.api.AiRemoveDraft
import dev.shed.api.AiRenameSession
import dev.shed.api.AiSend
import dev.shed.api.AiSession
import dev.shed.api.AiSetUnsent
import dev.shed.api.AiTab
import dev.shed.api.Call
import dev.shed.ui.LocalSession
import dev.shed.ui.common.ConfirmDialog
import dev.shed.ui.common.HSpace
import dev.shed.ui.common.Loading
import dev.shed.ui.common.TextDialog
import dev.shed.ui.bench.MenuItem
import dev.shed.ui.common.ago
import dev.shed.ui.common.clock
import dev.shed.ui.common.rememberRunner
import dev.shed.ui.theme.LocalShed

/**
 * The folder's sessions, newest first, with branches and draft sessions;
 * open, start new, rename. The field above filters them by title or, with
 * its toggle, searches the conversations' text ([ConversationSearch]).
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun SessionsSheet(
    ws: String,
    tab: String,
    vm: AiVm,
    sessions: List<AiSession>?,
    current: String?,
    canChange: Boolean,
    /** The session the conversation shows. */
    shown: String? = null,
    /** A hit tapped: open its session (unless shown) and find it there. */
    onFind: (FindRequest) -> Unit = {},
    onDismiss: () -> Unit,
) {
    val session = LocalSession.current
    val shed = LocalShed.current
    val context = LocalContext.current
    val runner = rememberRunner()
    var renaming by remember { mutableStateOf<AiSession?>(null) }
    // A long press: a session's menu, and one to delete after asking.
    var menuFor by remember { mutableStateOf<String?>(null) }
    var deleting by remember { mutableStateOf<AiSession?>(null) }
    var filter by rememberSaveable { mutableStateOf("") }
    var inText by rememberSaveable { mutableStateOf(false) }
    // Bumped by the keyboard's Search: search now, without waiting.
    var searchNow by remember { mutableIntStateOf(0) }
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Text(stringResource(R.string.ai_sessions), style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(horizontal = 16.dp))
        Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                value = filter,
                onValueChange = { filter = it.take(MAX_FIND_QUERY) },
                leadingIcon = { Icon(Icons.Default.Search, null) },
                placeholder = { Text(stringResource(if (inText) R.string.ai_search_text_placeholder else R.string.ai_sessions_filter), maxLines = 1) },
                singleLine = true,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { if (inText) searchNow++ }),
                modifier = Modifier.weight(1f),
            )
            val toggleLabel = stringResource(R.string.ai_search_text_toggle)
            IconToggleButton(
                checked = inText,
                onCheckedChange = { inText = it },
                modifier = Modifier.semantics { contentDescription = toggleLabel },
            ) {
                Icon(Icons.Default.FindInPage, null, tint = if (inText) shed.ink(shed.accent) else shed.textDim)
            }
        }
        if (inText) {
            ConversationSearch(ws, tab, filter, searchNow) { hit ->
                onDismiss()
                val request = FindRequest(hit.session, filter.trim(), FindTarget(hit.role, hit.excerpt, hit.nth.toInt()))
                // The session shown: find at once; another: opened first (where you may).
                if (hit.session == shown || canChange) onFind(request)
            }
            return@ModalBottomSheet
        }
        if (canChange) {
            TextButton(
                onClick = {
                    onDismiss()
                    runner.run { session.socket.call(ws, Call.AiOpenSession(AiOpenSession(tab, null))) }
                },
                modifier = Modifier.padding(horizontal = 8.dp),
            ) { Icon(Icons.Default.Add, null); HSpace(6); Text(stringResource(R.string.ai_new_session)) }
        }
        val needle = filter.trim()
        val list = if (needle.isEmpty()) sessions else sessions?.filter { it.title.contains(needle, ignoreCase = true) }
        if (list == null) {
            Loading(Modifier.padding(32.dp))
        } else {
            LazyColumn(contentPadding = PaddingValues(bottom = 32.dp)) {
                items(list, key = { it.id }) { s ->
                    val depth = s.depth?.toInt() ?: 0
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .background(if (s.id == current) shed.accent.copy(alpha = 0.12f) else Color.Transparent)
                            .combinedClickable(
                                onClick = {
                                    onDismiss()
                                    if (canChange) runner.run { session.socket.call(ws, Call.AiOpenSession(AiOpenSession(tab, s.id))) }
                                },
                                onLongClick = { if (canChange && s.draft != true) menuFor = s.id },
                            )
                            .padding(start = (16 + depth * 16).dp, end = 16.dp, top = 8.dp, bottom = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        when {
                            s.draft == true -> Icon(Icons.Default.EditNote, null, tint = shed.accent, modifier = Modifier.size(18.dp))
                            depth > 0 -> Icon(Icons.Default.SubdirectoryArrowRight, null, tint = shed.textDim, modifier = Modifier.size(18.dp))
                        }
                        if (s.draft == true || depth > 0) HSpace(8)
                        Column(Modifier.weight(1f)) {
                            Text(s.title, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            val drafts = s.drafts?.toInt() ?: 0
                            val draftsText = pluralStringResource(R.plurals.ai_drafts_kept, drafts, drafts)
                            val promptsText = pluralStringResource(R.plurals.ai_prompts, s.prompts.toInt(), s.prompts.toInt())
                            // Forked on purpose: what from, and after which prompt.
                            val forkText = s.fork?.let { f ->
                                val of = if (f.title.isEmpty()) stringResource(R.string.ai_fork) else stringResource(R.string.ai_fork_of, f.title)
                                f.after?.let { stringResource(R.string.ai_fork_after, of, it.toInt()) } ?: of
                            }
                            val parts = buildList {
                                forkText?.let { add(it) }
                                add(ago(context, s.modified.toLong()))
                                s.branch?.let { add(it) }
                                if (s.draft != true) add(promptsText)
                                if (s.draft == true || drafts > 0) add(draftsText)
                            }
                            Text(parts.joinToString(" · "), color = shed.textDim, style = MaterialTheme.typography.bodySmall)
                        }
                        DropdownMenu(expanded = menuFor == s.id, onDismissRequest = { menuFor = null }) {
                            MenuItem(Icons.Default.Edit, stringResource(R.string.ai_rename_session_ellipsis)) { menuFor = null; renaming = s }
                            MenuItem(Icons.Default.Delete, stringResource(R.string.ai_delete_session), color = shed.danger) { menuFor = null; deleting = s }
                        }
                    }
                }
            }
        }
    }
    deleting?.let { s ->
        val going = laterSessions(sessions.orEmpty(), s.id)
        val later = going.size
        val forks = forksOf(sessions.orEmpty(), going.map { it.id } + s.id)
        val prompts = pluralStringResource(R.plurals.ai_prompts, s.prompts.toInt(), s.prompts.toInt())
        val laterText = (if (later > 0) pluralStringResource(R.plurals.ai_delete_session_later, later, later) else "") +
            (if (forks > 0) pluralStringResource(R.plurals.ai_delete_session_forks, forks, forks) else "")
        val modified = s.modified.toLong()
        ConfirmDialog(
            title = stringResource(R.string.ai_delete_session_title),
            text = stringResource(R.string.ai_delete_session_body, s.title, "${clock(modified)} (${ago(context, modified)})", prompts, laterText),
            confirm = stringResource(R.string.ai_delete_session_confirm),
            onConfirm = {
                runner.run {
                    session.socket.call(ws, Call.AiDeleteSession(AiDeleteSession(tab, s.id)))
                    vm.loadSessions()
                }
            },
            onDismiss = { deleting = null },
        )
    }
    renaming?.let { s ->
        TextDialog(
            title = stringResource(R.string.ai_rename_session),
            initial = s.title,
            confirm = stringResource(R.string.rename),
            allowEmpty = true,
            onConfirm = { name ->
                runner.run {
                    session.socket.call(ws, Call.AiRenameSession(AiRenameSession(tab, s.id, name)))
                    vm.loadSessions()
                }
            },
            onDismiss = { renaming = null },
        )
    }
}

/** The sessions going on from `id` (continued or branched from it, and on from those).
 *  Forks made from it are not among them: they stand on their own. */
fun laterSessions(all: List<AiSession>, id: String): List<AiSession> {
    val out = mutableListOf<AiSession>()
    val stack = ArrayDeque(listOf(id))
    while (stack.isNotEmpty()) {
        val at = stack.removeLast()
        for (s in all) {
            if (s.parent == at && s.fork == null && s.id != id && s !in out) {
                out += s
                stack += s.id
            }
        }
    }
    return out
}

/** How many sessions were forked from those of `ids` (they stay when those go). */
fun forksOf(all: List<AiSession>, ids: List<String>): Int = all.count { s -> s.fork?.let { it.of in ids && s.id !in ids } == true }

/** The prompt with a draft merged into it: the draft at the end, after a
 *  blank line (alone, in a prompt with nothing in it), as the desktop does. */
fun mergedDraft(prompt: String, draft: String): String {
    val kept = prompt.trimEnd()
    return if (kept.isBlank()) draft else "$kept\n\n$draft"
}

/** The drafts of the session shown: send, edit (back into the prompt), merge into the prompt, delete. */
@Composable
fun DraftsSheet(ws: String, tab: String, ai: AiTab, current: String?, canChange: Boolean, onMerge: (String) -> Unit, onDismiss: () -> Unit) {
    val session = LocalSession.current
    val shed = LocalShed.current
    val runner = rememberRunner()
    var deleting by remember { mutableStateOf<Pair<Int, AiDraft>?>(null) }
    val drafts = ai.drafts.orEmpty().withIndex().filter { it.value.session == current }
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Text(stringResource(R.string.ai_drafts), style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(horizontal = 16.dp))
        if (drafts.isEmpty()) {
            Text(stringResource(R.string.ai_no_drafts), color = shed.textDim, modifier = Modifier.padding(16.dp))
        }
        LazyColumn(contentPadding = PaddingValues(bottom = 32.dp)) {
            items(drafts, key = { it.index }) { (index, draft) ->
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
                    Text(draft.text, maxLines = 6, overflow = TextOverflow.Ellipsis)
                    if (canChange) {
                        Row {
                            TextButton(onClick = {
                                onDismiss()
                                runner.run {
                                    session.socket.call(ws, Call.AiSend(AiSend(tab, draft.text, null)))
                                    session.socket.call(ws, Call.AiRemoveDraft(AiRemoveDraft(tab, index.toUInt(), draft.text)))
                                }
                            }) { Icon(Icons.AutoMirrored.Filled.Send, null); HSpace(6); Text(stringResource(R.string.send)) }
                            TextButton(onClick = {
                                onDismiss()
                                runner.run {
                                    session.socket.call(ws, Call.AiSetUnsent(AiSetUnsent(tab, draft.text)))
                                    session.socket.call(ws, Call.AiRemoveDraft(AiRemoveDraft(tab, index.toUInt(), draft.text)))
                                }
                            }) { Icon(Icons.Default.Edit, null); HSpace(6); Text(stringResource(R.string.ai_edit)) }
                            // At the end of what is in the prompt; the draft stays.
                            TextButton(onClick = {
                                onDismiss()
                                onMerge(draft.text)
                            }) { Icon(Icons.Default.Add, null); HSpace(6); Text(stringResource(R.string.ai_merge_draft)) }
                            TextButton(
                                onClick = { deleting = index to draft },
                                colors = ButtonDefaults.textButtonColors(contentColor = shed.danger),
                            ) { Text(stringResource(R.string.delete_ellipsis)) }
                        }
                    }
                }
            }
        }
    }
    deleting?.let { (index, draft) ->
        ConfirmDialog(
            title = stringResource(R.string.ai_delete_draft),
            text = draft.text.take(200),
            confirm = stringResource(R.string.delete),
            onConfirm = { runner.run { session.socket.call(ws, Call.AiRemoveDraft(AiRemoveDraft(tab, index.toUInt(), draft.text))) } },
            onDismiss = { deleting = null },
        )
    }
}

/** How long typing waits before searching the conversations' text. */
private const val SEARCH_DELAY_MS = 400L

/**
 * The conversations' text searched for [query] (by the workspace: your
 * prompts and Claude's answers), after a pause in typing once it has two
 * characters, at once when [now] is bumped (the keyboard's Search). Per
 * conversation its title, when, its parts; its snippets with the matches
 * marked. A snippet opens its message ([onHit]); a title, its first.
 */
@Composable
private fun ConversationSearch(ws: String, tab: String, query: String, now: Int, onHit: (AiFoundHit) -> Unit) {
    val session = LocalSession.current
    val shed = LocalShed.current
    val context = LocalContext.current
    var found by remember { mutableStateOf<AiFound?>(null) }
    var foundFor by remember { mutableStateOf("") }
    var searching by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var handled by remember { mutableIntStateOf(now) }
    LaunchedEffect(query, now) {
        val q = query.trim()
        val atOnce = now != handled
        handled = now
        if (q.isEmpty() || (q.length < 2 && !atOnce)) {
            found = null
            error = null
            searching = false
            return@LaunchedEffect
        }
        if (!atOnce) delay(SEARCH_DELAY_MS)
        searching = true
        error = null
        try {
            val reply = session.socket.call(ws, Call.AiSearch(AiSearch(tab, q)))
            found = (reply as? Reply.AiFound)?.content
            foundFor = q
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            error = errorText(context, e)
            found = null
        } finally {
            searching = false
        }
    }
    val (all, _) = findStyles()
    LazyColumn(contentPadding = PaddingValues(bottom = 32.dp)) {
        if (searching) {
            item(key = "searching") {
                Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 1.5.dp)
                    HSpace(8)
                    Text(stringResource(R.string.ai_searching), color = shed.textDim, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
        error?.let { e ->
            item(key = "error") { Text(e, color = shed.danger, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) }
        }
        val result = found
        if (result != null && !searching) {
            if (result.conversations.isEmpty()) {
                item(key = "none") {
                    Text(stringResource(R.string.ai_search_none, foundFor), color = shed.textDim, modifier = Modifier.padding(16.dp))
                }
            }
            for (c in result.conversations) {
                item(key = "c-" + c.session) {
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .clickable(enabled = c.hits.isNotEmpty()) { c.hits.firstOrNull()?.let(onHit) }
                            .padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 4.dp),
                    ) {
                        Text(c.title, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        val parts = c.parts.toInt()
                        val line = listOfNotNull(
                            ago(context, c.modified.toLong()),
                            if (parts > 1) pluralStringResource(R.plurals.ai_search_parts, parts, parts) else null,
                        )
                        Text(line.joinToString(" · "), color = shed.textDim, style = MaterialTheme.typography.bodySmall)
                    }
                }
                items(c.hits.size, key = { "h-" + c.session + "-" + it }) { i ->
                    val hit = c.hits[i]
                    val text = remember(hit, all) {
                        buildAnnotatedString {
                            append(hit.text)
                            for (r in textRanges(hit.text, hit.ranges)) addStyle(all, r.first, r.last + 1)
                        }
                    }
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .heightIn(min = 40.dp)
                            .clickable { onHit(hit) }
                            .padding(start = 24.dp, end = 16.dp, top = 6.dp, bottom = 6.dp),
                    ) {
                        Text(
                            stringResource(if (hit.role == "user") R.string.ai_search_you else R.string.ai_search_claude),
                            color = if (hit.role == "user") shed.ink(shed.accent) else shed.textDim,
                            style = MaterialTheme.typography.labelSmall,
                            modifier = Modifier.padding(top = 2.dp).widthIn(min = 48.dp),
                        )
                        Text(text, style = MaterialTheme.typography.bodySmall, maxLines = 3, overflow = TextOverflow.Ellipsis)
                    }
                }
                if (c.more) {
                    item(key = "more-" + c.session) {
                        Text(
                            stringResource(R.string.ai_search_more),
                            color = shed.textDim,
                            style = MaterialTheme.typography.labelSmall,
                            modifier = Modifier.padding(start = 24.dp, end = 16.dp, bottom = 4.dp),
                        )
                    }
                }
            }
            if (!result.complete) {
                item(key = "stopped") {
                    Text(
                        pluralStringResource(R.plurals.ai_search_stopped, result.total.toInt(), result.read.toInt(), result.total.toInt()),
                        color = shed.textDim,
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.padding(16.dp),
                    )
                }
            }
        }
    }
}
