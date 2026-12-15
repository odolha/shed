package dev.shed.ui.ai

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.CreateNewFolder
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.shed.R
import dev.shed.api.AiActivity
import dev.shed.api.AiGrant
import dev.shed.api.AiGrantAccess
import dev.shed.api.AiRevokeAccess
import dev.shed.api.AiInfo
import dev.shed.api.AiSpend
import dev.shed.api.AiStoppedAgent
import dev.shed.api.Call
import dev.shed.api.AiSettings
import dev.shed.api.AiTab
import dev.shed.ui.bench.FolderPicker
import dev.shed.ui.common.ConfirmDialog
import dev.shed.ui.common.HSpace
import dev.shed.ui.common.SectionTitle
import dev.shed.ui.common.tildePath
import dev.shed.ui.theme.LocalShed

/** Claude Code's mode that lets it do everything without asking. */
const val FULL_AUTO = "bypassPermissions"

/** One choice of the sheet: its value, its name (`null`: the sheet's default name) and whether it is the tab's. */
data class SettingChoice(val value: String, val name: String?, val detail: String?, val selected: Boolean)

/** What the AI tab's settings sheet offers, from the tab and what Claude Code says it has. */
data class AiSettingsChoices(
    val models: List<SettingChoice>,
    /** Empty when the model has no efforts to choose; the first is the model's own (`""`). */
    val efforts: List<SettingChoice>,
    val modes: List<SettingChoice>,
    val follow: Boolean,
    val browser: Boolean,
    val folders: List<String>,
)

/** The sheet's choices for [ai]: its model ("default" when none), effort, mode, switches and folders. */
fun settingsChoices(ai: AiTab, info: AiInfo): AiSettingsChoices {
    val current = ai.model ?: "default"
    val model = info.models.firstOrNull { it.value == current }
    val models = info.models.map { SettingChoice(it.value, it.name, it.description?.takeIf { d -> d.isNotBlank() }, it.value == current) }
        .ifEmpty { listOf(SettingChoice(current, ai.model, null, true)) }
    val effort = ai.effort.orEmpty()
    val efforts = model?.efforts.orEmpty().takeIf { it.isNotEmpty() }?.let { list ->
        listOf(SettingChoice("", null, null, effort.isEmpty())) + list.map { SettingChoice(it, it, null, it == effort) }
    }.orEmpty()
    val known = MODES.map { it.first }
    val modes = known.map { SettingChoice(it, null, null, it == ai.mode) } +
        // A mode this version does not know, as the workspace says it.
        listOfNotNull(ai.mode.takeIf { it !in known }?.let { SettingChoice(it, it, null, true) })
    return AiSettingsChoices(models, efforts, modes, ai.follow == true, ai.browser == true, ai.addDirs.orEmpty())
}

/** The change picking model [value] makes: "default" goes back to the default (`""`). */
fun pickModel(tab: String, value: String): AiSettings = AiSettings(tab, model = if (value == "default") "" else value)

/** What picking a mode does: nothing (it is the tab's), asks first (Full Auto), or the change. */
sealed interface ModePick {
    data object Same : ModePick
    data object AskFirst : ModePick
    data class Change(val settings: AiSettings) : ModePick
}

fun pickMode(tab: String, current: String, value: String): ModePick = when (value) {
    current -> ModePick.Same
    FULL_AUTO -> ModePick.AskFirst
    else -> ModePick.Change(AiSettings(tab, mode = value))
}

/** The percentages a spending stop offers (0: off). */
val STOP_AT = listOf(0, 50, 70, 80, 90, 95)
/** The windows a steady-pace stop keeps to, as shed.toml names them, with their labels. */
val PACES = listOf("off" to R.string.ai_spend_pace_off, "5h" to R.string.ai_spend_pace_5h, "week" to R.string.ai_spend_pace_week, "both" to R.string.ai_spend_pace_both)

/** One row of the spending stop: the percentages (or paces) and which is the tab's. */
data class SpendChoices(
    val fiveHour: List<SettingChoice>,
    val week: List<SettingChoice>,
    val pace: List<SettingChoice>,
    val own: Boolean,
    /** The background agents it stops start again by themselves when it lets go. */
    val resumeAgents: Boolean,
)

/** The tab's spending stop as the sheet shows it (names `null`: Off). */
fun spendChoices(ai: AiTab): SpendChoices {
    val spend = ai.spend ?: AiSpend()
    fun percents(current: UInt?): List<SettingChoice> {
        val at = current?.toInt() ?: 0
        val list = if (at in STOP_AT) STOP_AT else (STOP_AT + at).sorted()
        return list.map { SettingChoice(it.toString(), if (it == 0) null else "$it %", null, it == at) }
    }
    val pace = spend.pace?.takeIf { it.isNotEmpty() } ?: "off"
    return SpendChoices(percents(spend.fiveHour), percents(spend.week), PACES.map { SettingChoice(it.first, null, null, it.first == pace) }, ai.spendOwn == true, ai.resumeAgents == true)
}

/** The change picking [value] in a row of the spending stop makes: the whole stop, that row changed. */
fun pickSpend(tab: String, ai: AiTab, row: String, value: String): AiSettings {
    val now = ai.spend ?: AiSpend()
    val spend = AiSpend(now.fiveHour, now.week, now.pace?.takeIf { it.isNotEmpty() } ?: "off")
    val percent = value.toUIntOrNull()?.takeIf { it > 0u }
    return AiSettings(
        tab,
        spend = when (row) {
            "fiveHour" -> spend.copy(fiveHour = percent)
            "week" -> spend.copy(week = percent)
            else -> spend.copy(pace = value)
        },
    )
}

/** While the tab's spending stop holds and Claude is free, sending asks first. */
fun asksOverLimit(ai: AiTab): Boolean = ai.held != null && ai.activity == AiActivity.Idle

/** The same call, sent although the spending stop holds. */
fun forced(c: Call): Call = when (c) {
    is Call.AiSend -> Call.AiSend(c.content.copy(force = true))
    is Call.AiEdit -> Call.AiEdit(c.content.copy(force = true))
    is Call.AiQueued -> Call.AiQueued(c.content.copy(force = true))
    else -> c
}

/** About as long as a stopped agent's description gets where it is named (as the workspace's notices). */
const val AGENT_DESCRIPTION_MAX = 60

/** [text] on one line (its whitespace one space each), cut to about [max] characters: at a word when one ends near there, with "…". */
fun shortened(text: String, max: Int = AGENT_DESCRIPTION_MAX): String {
    val flat = text.split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
    if (flat.codePointCount(0, flat.length) <= max) return flat
    val cut = flat.substring(0, flat.offsetByCodePoints(0, max))
    // Back to the end of a word, unless that loses much.
    val space = cut.lastIndexOf(' ')
    val atWord = if (space >= 0 && cut.codePointCount(0, space) * 5 >= max * 4) cut.substring(0, space) else cut
    return atWord.trimEnd(',', ';', ':', '.', ' ') + "…"
}

/** The agents by their descriptions, shortened: “a”, “b”. */
fun agentNames(agents: List<AiStoppedAgent>): String = agents.joinToString(", ") { "“${shortened(it.description)}”" }

/**
 * The background agents the spending stop stopped, as the prompt tells of
 * them: while it holds, a line in its strip; once it let go, a strip of their
 * own with Dismiss, and Resume Agents when they do not start again by themselves.
 */
data class StoppedAgents(val count: Int, val names: String, val held: Boolean, val resumes: Boolean) {
    /** Their own strip above the prompt (while the stop holds they are a line of its strip). */
    val strip: Boolean get() = !held
    /** Resume Agents offered: the stop let go and they do not start again by themselves. */
    val offersResume: Boolean get() = !held && !resumes
}

/** What the tab has to say about its stopped agents; `null`: none. */
fun stoppedAgents(ai: AiTab): StoppedAgents? = ai.stoppedAgents.orEmpty().takeIf { it.isNotEmpty() }?.let {
    StoppedAgents(it.size, agentNames(it), ai.held != null, ai.resumeAgents == true)
}

/** The change the switch "Resume stopped agents when the limit lets go" makes. */
fun pickResumeAgents(tab: String, on: Boolean): AiSettings = AiSettings(tab, resumeAgents = on)

/** How long access beyond the fence lasts, as the sheet offers it: its label, minutes (`null`: none), for the conversation. */
val GRANT_DURATIONS: List<Triple<Int, UInt?, Boolean>> = listOf(
    Triple(R.string.ai_fence_for_15, 15u, false),
    Triple(R.string.ai_fence_for_60, 60u, false),
    Triple(R.string.ai_fence_for_240, 240u, false),
    Triple(R.string.ai_fence_for_session, null, true),
    Triple(R.string.ai_fence_forever, null, false),
)

/** The tab's fence as the sheet shows it: on or off, whose setting, the sandbox, the grants in force. */
data class FenceChoices(val on: Boolean, val own: Boolean, val sandboxed: Boolean, val grants: List<AiGrant>)

fun fenceChoices(ai: AiTab, now: Long): FenceChoices {
    val on = ai.fence == true
    val grants = if (on) ai.grants.orEmpty().filter { g -> g.until?.let { it.toLong() > now } ?: true } else emptyList()
    return FenceChoices(on, ai.fenceOwn == true, ai.sandbox == true, grants)
}

/** How long a grant has left: whole minutes (under a minute: 0), else for the conversation or until taken back (`null`). */
fun grantMinutesLeft(g: AiGrant, now: Long): Long? = g.until?.let { maxOf(0L, it.toLong() - now) / 60 }

/** Asks for access to [path] beyond the fence: read only or read and write, for [GRANT_DURATIONS]'s [duration]-th. */
fun grantCall(tab: String, path: String, write: Boolean, duration: Int): Call {
    val (_, minutes, session) = GRANT_DURATIONS.getOrElse(duration) { GRANT_DURATIONS[1] }
    return Call.AiGrantAccess(AiGrantAccess(tab, path.trim(), write, minutes, if (minutes == null) session else null))
}

fun revokeCall(tab: String, path: String): Call = Call.AiRevokeAccess(AiRevokeAccess(tab, path))

/** The folders with [path] added (once). */
fun withFolder(folders: List<String>, path: String): List<String> =
    if (path.isBlank() || folders.any { it.trimEnd('/') == path.trimEnd('/') }) folders else folders + path

/**
 * The AI tab's settings, from the icon beside Send: the model, its effort,
 * the mode (Full Auto asks first), following edits, the browser and the
 * folders Claude works in besides the tab's.
 */
@Composable
fun AiSettingsSheet(
    ws: String,
    tab: String,
    ai: AiTab,
    info: AiInfo,
    home: String,
    set: (AiSettings) -> Unit,
    call: (Call) -> Unit = {},
    onDismiss: () -> Unit,
) {
    val shed = LocalShed.current
    val choices = settingsChoices(ai, info)
    var fullAuto by remember { mutableStateOf(false) }
    var picking by remember { mutableStateOf(false) }
    var fenceOff by remember { mutableStateOf(false) }
    var granting by remember { mutableStateOf(false) }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).navigationBarsPadding().padding(bottom = 12.dp)) {
            SectionTitle(stringResource(R.string.ai_model))
            for (m in choices.models) {
                ChoiceRow(m.name ?: stringResource(R.string.ai_default_model), m.detail, m.selected) {
                    if (!m.selected) set(pickModel(tab, m.value))
                }
            }
            if (choices.efforts.isNotEmpty()) {
                SectionTitle(stringResource(R.string.ai_effort_title))
                FlowRow(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (e in choices.efforts) {
                        FilterChip(
                            selected = e.selected,
                            onClick = { if (!e.selected) set(AiSettings(tab, effort = e.value)) },
                            label = { Text(e.name ?: stringResource(R.string.ai_effort_model)) },
                            leadingIcon = if (e.selected) ({ Icon(Icons.Default.Check, null, Modifier.size(18.dp)) }) else null,
                            colors = FilterChipDefaults.filterChipColors(
                                selectedContainerColor = shed.accent.copy(alpha = 0.22f),
                                selectedLabelColor = shed.text,
                                selectedLeadingIconColor = shed.ink(shed.accent),
                            ),
                        )
                    }
                }
            }
            SectionTitle(stringResource(R.string.ai_mode_title))
            for (m in choices.modes) {
                val danger = m.value == FULL_AUTO
                val name = MODES.firstOrNull { it.first == m.value }?.second?.let { stringResource(it) } ?: m.name.orEmpty()
                ChoiceRow(
                    name + if (danger && !m.selected) "…" else "",
                    null,
                    m.selected,
                    color = if (danger) shed.danger else null,
                ) {
                    when (val pick = pickMode(tab, ai.mode, m.value)) {
                        ModePick.Same -> {}
                        ModePick.AskFirst -> fullAuto = true
                        is ModePick.Change -> set(pick.settings)
                    }
                }
            }
            SectionTitle(stringResource(R.string.ai_while_it_works))
            SwitchRow(stringResource(R.string.ai_follow), stringResource(R.string.ai_follow_detail), choices.follow) {
                set(AiSettings(tab, follow = it))
            }
            SwitchRow(stringResource(R.string.ai_browser), stringResource(R.string.ai_browser_detail), choices.browser) {
                set(AiSettings(tab, browser = it))
            }
            SectionTitle(stringResource(R.string.ai_spend_title))
            val spend = spendChoices(ai)
            for ((row, label, options) in listOf(
                Triple("fiveHour", R.string.ai_spend_five_hour, spend.fiveHour),
                Triple("week", R.string.ai_spend_week, spend.week),
                Triple("pace", R.string.ai_spend_pace, spend.pace),
            )) {
                Text(stringResource(label), modifier = Modifier.padding(start = 16.dp, top = 4.dp))
                FlowRow(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (o in options) {
                        val name = if (row == "pace") PACES.first { it.first == o.value }.second.let { stringResource(it) } else o.name ?: stringResource(R.string.ai_spend_off)
                        FilterChip(
                            selected = o.selected,
                            onClick = { if (!o.selected) set(pickSpend(tab, ai, row, o.value)) },
                            label = { Text(name) },
                            colors = FilterChipDefaults.filterChipColors(selectedContainerColor = shed.accent.copy(alpha = 0.22f), selectedLabelColor = shed.text),
                        )
                    }
                }
            }
            SwitchRow(stringResource(R.string.ai_spend_resume_agents), stringResource(R.string.ai_spend_resume_agents_detail), spend.resumeAgents) {
                set(pickResumeAgents(tab, it))
            }
            Text(
                stringResource(if (spend.own) R.string.ai_spend_note_own else R.string.ai_spend_note_default),
                color = shed.textDim,
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
            )
            if (spend.own) {
                TextButton(onClick = { set(AiSettings(tab, spendDefault = true)) }, modifier = Modifier.padding(horizontal = 8.dp)) {
                    Text(stringResource(R.string.ai_spend_use_defaults))
                }
            }
            SectionTitle(stringResource(R.string.ai_fence_title))
            val fence = fenceChoices(ai, System.currentTimeMillis() / 1000)
            SwitchRow(
                stringResource(R.string.ai_fence_on),
                stringResource(if (!fence.on) R.string.ai_fence_detail_off else if (fence.sandboxed) R.string.ai_fence_detail else R.string.ai_fence_detail_no_sandbox),
                fence.on,
            ) { on -> if (on) set(AiSettings(tab, fence = true)) else fenceOff = true }
            for (g in fence.grants) {
                Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Default.Folder, null, tint = shed.textDim, modifier = Modifier.size(20.dp))
                    HSpace(12)
                    Text(grantText(g, home), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                    TextButton(onClick = { call(revokeCall(tab, g.path)) }) { Text(stringResource(R.string.ai_fence_take_back)) }
                }
            }
            if (fence.on) {
                TextButton(onClick = { granting = true }, modifier = Modifier.padding(horizontal = 8.dp)) {
                    Icon(Icons.Default.CreateNewFolder, null)
                    HSpace(8)
                    Text(stringResource(R.string.ai_fence_grant))
                }
            }
            if (fence.own) {
                TextButton(onClick = { set(AiSettings(tab, fenceDefault = true)) }, modifier = Modifier.padding(horizontal = 8.dp)) {
                    Text(stringResource(R.string.ai_spend_use_defaults))
                }
            }
            SectionTitle(stringResource(R.string.ai_folders))
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Default.Folder, null, tint = shed.textDim, modifier = Modifier.size(20.dp))
                HSpace(12)
                Text(tildePath(ai.folder, home), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                Text(stringResource(R.string.ai_folder_main), color = shed.textDim, fontSize = 12.sp)
            }
            for (dir in choices.folders) {
                Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Default.Folder, null, tint = shed.textDim, modifier = Modifier.size(20.dp))
                    HSpace(12)
                    Text(tildePath(dir, home), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                    IconButton(onClick = { set(AiSettings(tab, addDirs = choices.folders - dir)) }) {
                        Icon(Icons.Default.Close, stringResource(R.string.ai_folder_remove, dir))
                    }
                }
            }
            TextButton(onClick = { picking = true }, modifier = Modifier.padding(horizontal = 8.dp)) {
                Icon(Icons.Default.CreateNewFolder, null)
                HSpace(8)
                Text(stringResource(R.string.ai_folder_add))
            }
            Text(
                stringResource(R.string.ai_folders_note),
                color = shed.textDim,
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.padding(horizontal = 16.dp),
            )
        }
    }
    if (fullAuto) {
        ConfirmDialog(
            title = stringResource(R.string.mode_full_auto_title),
            text = stringResource(R.string.mode_full_auto_text),
            confirm = stringResource(R.string.mode_full_auto),
            onConfirm = { set(AiSettings(tab, mode = FULL_AUTO)) },
            onDismiss = { fullAuto = false },
        )
    }
    if (fenceOff) {
        ConfirmDialog(
            title = stringResource(R.string.ai_fence_off_title),
            text = stringResource(R.string.ai_fence_off_text),
            confirm = stringResource(R.string.ai_fence_off_ok),
            onConfirm = { set(AiSettings(tab, fence = false)) },
            onDismiss = { fenceOff = false },
        )
    }
    if (granting) {
        GrantDialog(ws, ai.folder, home, onGrant = { path, write, duration -> call(grantCall(tab, path, write, duration)) }) { granting = false }
    }
    if (picking) {
        FolderPicker(
            ws = ws,
            start = ai.folder,
            home = home,
            title = stringResource(R.string.ai_folder_add_title),
            onPick = { path -> withFolder(choices.folders, path).takeIf { it != choices.folders }?.let { set(AiSettings(tab, addDirs = it)) } },
            onDismiss = { picking = false },
        )
    }
}

/** A grant beyond the fence in a line: `Claude may read ~/other · 12 min left`. */
@Composable
fun grantText(g: AiGrant, home: String): String {
    val left = when (val m = grantMinutesLeft(g, System.currentTimeMillis() / 1000)) {
        null -> stringResource(if (g.thisSession == true) R.string.ai_fence_left_session else R.string.ai_fence_left_forever)
        0L -> stringResource(R.string.ai_fence_left_under_minute)
        else -> pluralStringResource(R.plurals.ai_fence_left_minutes, m.toInt().coerceAtMost(100_000), m)
    }
    return stringResource(if (g.write == true) R.string.ai_fence_grant_write else R.string.ai_fence_grant_read, tildePath(g.path, home), left)
}

/** Grant Access: a folder (typed, picked, or the whole home folder), read only or read and write, for how long. */
@Composable
private fun GrantDialog(ws: String, start: String, home: String, onGrant: (String, Boolean, Int) -> Unit, onDismiss: () -> Unit) {
    val shed = LocalShed.current
    var path by remember { mutableStateOf("") }
    var write by remember { mutableStateOf(false) }
    var duration by remember { mutableIntStateOf(1) }
    var picking by remember { mutableStateOf(false) }
    val chip = @Composable { selected: Boolean, label: String, onClick: () -> Unit ->
        FilterChip(
            selected = selected,
            onClick = onClick,
            label = { Text(label) },
            colors = FilterChipDefaults.filterChipColors(selectedContainerColor = shed.accent.copy(alpha = 0.22f), selectedLabelColor = shed.text),
        )
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.ai_fence_grant_title)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = path,
                    onValueChange = { path = it },
                    singleLine = true,
                    label = { Text(stringResource(R.string.ai_fence_path)) },
                    placeholder = { Text(stringResource(R.string.ai_fence_path_hint)) },
                    modifier = Modifier.fillMaxWidth(),
                )
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    chip(false, stringResource(R.string.ai_fence_pick)) { picking = true }
                    chip(path == "~", stringResource(R.string.ai_fence_home)) { path = "~" }
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    chip(!write, stringResource(R.string.ai_fence_read)) { write = false }
                    chip(write, stringResource(R.string.ai_fence_write)) { write = true }
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    GRANT_DURATIONS.forEachIndexed { i, (label, _, _) -> chip(duration == i, stringResource(label)) { duration = i } }
                }
                Text(stringResource(R.string.ai_fence_note), color = shed.textDim, style = MaterialTheme.typography.bodySmall)
            }
        },
        confirmButton = {
            TextButton(enabled = path.isNotBlank(), onClick = {
                onGrant(path, write, duration)
                onDismiss()
            }) { Text(stringResource(R.string.ai_fence_grant_ok)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
    if (picking) {
        FolderPicker(ws = ws, start = start, home = home, title = stringResource(R.string.ai_fence_grant_title), onPick = { path = it }, onDismiss = { picking = false })
    }
}

@Composable
private fun ChoiceRow(name: String, detail: String?, selected: Boolean, color: Color? = null, onClick: () -> Unit) {
    val shed = LocalShed.current
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .selectable(selected = selected, role = Role.RadioButton, onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RadioButton(
            selected = selected,
            onClick = null,
            colors = if (color != null) RadioButtonDefaults.colors(selectedColor = color, unselectedColor = color) else RadioButtonDefaults.colors(),
        )
        HSpace(12)
        Column(Modifier.weight(1f)) {
            Text(name, color = color ?: shed.text, style = MaterialTheme.typography.bodyLarge)
            if (detail != null) Text(detail, color = shed.textDim, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable
private fun SwitchRow(name: String, detail: String, on: Boolean, onChange: (Boolean) -> Unit) {
    val shed = LocalShed.current
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .toggleable(value = on, role = Role.Switch, onValueChange = onChange)
            .padding(horizontal = 16.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(name, style = MaterialTheme.typography.bodyLarge)
            Text(detail, color = shed.textDim, style = MaterialTheme.typography.bodySmall)
        }
        HSpace(12)
        Switch(checked = on, onCheckedChange = null)
    }
}
