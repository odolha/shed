package dev.shed.ui.ai

import androidx.compose.foundation.ExperimentalFoundationApi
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

/** The folder's sessions, newest first, with branches and draft sessions; open, start new, rename. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun SessionsSheet(
    ws: String,
    tab: String,
    vm: AiVm,
    sessions: List<AiSession>?,
    current: String?,
    canChange: Boolean,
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
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Text(stringResource(R.string.ai_sessions), style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(horizontal = 16.dp))
        if (canChange) {
            TextButton(
                onClick = {
                    onDismiss()
                    runner.run { session.socket.call(ws, Call.AiOpenSession(AiOpenSession(tab, null))) }
                },
                modifier = Modifier.padding(horizontal = 8.dp),
            ) { Icon(Icons.Default.Add, null); HSpace(6); Text(stringResource(R.string.ai_new_session)) }
        }
        val list = sessions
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
