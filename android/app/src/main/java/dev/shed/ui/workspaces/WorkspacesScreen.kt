package dev.shed.ui.workspaces

import androidx.annotation.StringRes
import androidx.compose.foundation.combinedClickable
import androidx.compose.material.icons.automirrored.filled.OpenInNew
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.FolderOpen
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import dev.shed.api.BenchOnly
import dev.shed.api.BenchRef
import dev.shed.api.LoadBench
import dev.shed.api.RenameBench
import dev.shed.api.SetParked
import dev.shed.data.Settings
import dev.shed.ui.common.ParkedMark
import dev.shed.ui.common.ShedIcons
import androidx.compose.material3.IconToggleButton
import androidx.compose.material3.LocalContentColor
import dev.shed.net.Connection
import dev.shed.ui.common.ChoiceMenu
import dev.shed.ui.common.ConfirmDialog
import dev.shed.ui.common.MenuChoice
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Devices
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.VisibilityOff
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.navigation.NavController
import dev.shed.R
import dev.shed.api.Bench
import dev.shed.api.Call
import dev.shed.api.ClosedBench
import dev.shed.api.NewBench
import dev.shed.api.Policy
import dev.shed.api.Reply
import dev.shed.api.WorkspaceInfo
import dev.shed.api.WorkspaceState
import dev.shed.ui.LocalSession
import dev.shed.ui.Routes
import dev.shed.ui.common.Chip
import dev.shed.ui.common.Dot
import dev.shed.ui.common.EmptyNote
import dev.shed.ui.common.HSpace
import dev.shed.ui.common.LimitBars
import dev.shed.ui.common.ShedScaffold
import dev.shed.ui.common.TextDialog
import dev.shed.ui.common.VSpace
import dev.shed.ui.common.ago
import dev.shed.ui.common.aiCounts
import dev.shed.ui.common.benchColor
import dev.shed.ui.common.rememberRunner
import dev.shed.ui.common.tildePath
import dev.shed.ui.theme.LocalShed

/** What a long press on a bench's row offers. */
enum class BenchMenu(@StringRes override val label: Int) : MenuChoice {
    Open(R.string.open),
    Load(R.string.bench_load),
    LoadStart(R.string.bench_load_start),
    Rename(R.string.bench_rename),
    Park(R.string.bench_park),
    Unpark(R.string.bench_unpark),
    Close(R.string.bench_close),
    ;

    override val icon: ImageVector get() = when (this) {
        Open -> Icons.AutoMirrored.Filled.OpenInNew
        Load -> Icons.Default.FolderOpen
        LoadStart -> Icons.Default.PlayArrow
        Rename -> Icons.Default.Edit
        Park -> ShedIcons.Park
        Unpark -> ShedIcons.ParkOff
        Close -> Icons.Default.Close
    }
    override val danger: Boolean get() = this == Close
}

/**
 * A running bench's menu (Open, Rename…, Park or Unpark, Close…) or a closed
 * one's (Open, Load, Load and Start, Rename…, Park or Unpark); view only: Open.
 */
fun benchMenu(running: Boolean, canChange: Boolean, parked: Boolean = false): List<BenchMenu> {
    val park = if (parked) BenchMenu.Unpark else BenchMenu.Park
    return when {
        !canChange -> listOf(BenchMenu.Open)
        running -> listOf(BenchMenu.Open, BenchMenu.Rename, park, BenchMenu.Close)
        else -> listOf(BenchMenu.Open, BenchMenu.Load, BenchMenu.LoadStart, BenchMenu.Rename, park)
    }
}

/**
 * The closed benches listed: with "Hide parked benches" on, no parked ones.
 * Running benches (open or hidden) are always listed, parked or not.
 */
fun listedClosed(closed: List<ClosedBench>, hideParked: Boolean): List<ClosedBench> =
    if (hideParked) closed.filter { it.parked != true } else closed

/** Every workspace linked to the nexus, online or not, with its benches; pulling down connects again for a fresh look. */
@Composable
fun WorkspacesScreen(nav: NavController) {
    val socket = LocalSession.current.socket
    val workspaces by socket.workspaces.collectAsState()
    val states by socket.states.collectAsState()
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val settings = remember { Settings(context) }
    var hideParked by remember { mutableStateOf(settings.hideParked) }
    var pulled by remember { mutableStateOf(false) }
    fun refresh() {
        pulled = true
        scope.launch {
            socket.reconnect()
            withTimeoutOrNull(10_000) { socket.connection.first { it is Connection.Online || it is Connection.Closed } }
            pulled = false
        }
    }
    ShedScaffold(
        title = stringResource(R.string.app_name),
        onBack = null,
        actions = {
            IconToggleButton(checked = hideParked, onCheckedChange = { hideParked = it; settings.hideParked = it }) {
                Icon(
                    ShedIcons.ParkOff,
                    stringResource(R.string.workspaces_hide_parked),
                    tint = if (hideParked) LocalShed.current.accent else LocalContentColor.current,
                )
            }
            IconButton(onClick = { nav.navigate(Routes.DEVICES) }) {
                Icon(Icons.Default.Devices, stringResource(R.string.devices_title))
            }
            IconButton(onClick = { nav.navigate(Routes.SETTINGS) }) {
                Icon(Icons.Default.Settings, stringResource(R.string.settings_title))
            }
        },
    ) { padding ->
        PullToRefreshBox(isRefreshing = pulled, onRefresh = ::refresh, modifier = Modifier.fillMaxSize().padding(padding)) {
            LazyColumn(
                Modifier.fillMaxSize(),
                contentPadding = androidx.compose.foundation.layout.PaddingValues(12.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                if (workspaces.isEmpty()) {
                    item { EmptyNote(stringResource(R.string.workspaces_empty)) }
                }
                items(workspaces, key = { it.id }) { ws -> WorkspaceCard(nav, ws, states[ws.id], hideParked) }
            }
        }
    }
}

@Composable
private fun WorkspaceCard(nav: NavController, ws: WorkspaceInfo, state: WorkspaceState?, hideParked: Boolean) {
    val shed = LocalShed.current
    val context = LocalContext.current
    val runner = rememberRunner()
    val session = LocalSession.current
    var showClosed by rememberSaveable(ws.id) { mutableStateOf(false) }
    var newBench by rememberSaveable { mutableStateOf(false) }
    var renaming by remember { mutableStateOf<BenchRef?>(null) }
    var renameFrom by remember { mutableStateOf("") }
    var closing by remember { mutableStateOf<Bench?>(null) }
    val canChange = ws.online && ws.policy == Policy.Full
    fun park(ref: BenchRef, parked: Boolean) = runner.run { session.socket.call(ws.id, Call.SetParked(SetParked(ref, parked))) }
    fun load(name: String, start: Boolean) = runner.run {
        val reply = session.socket.call(ws.id, Call.LoadBench(LoadBench(name, start)))
        if (reply is Reply.Bench) nav.navigate(Routes.bench(ws.id, reply.content))
    }
    Card(colors = CardDefaults.cardColors(containerColor = shed.surface)) {
        Column(Modifier.padding(vertical = 8.dp)) {
            Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Dot(if (ws.online) shed.good else shed.textDim, 10)
                HSpace(8)
                Column(Modifier.weight(1f)) {
                    Text(ws.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    val seen = if (ws.online) {
                        stringResource(R.string.workspace_online)
                    } else {
                        stringResource(R.string.workspace_offline_since, ago(context, ws.seen.toLong()))
                    }
                    Text(
                        listOfNotNull(seen, ws.version?.takeIf { it.isNotEmpty() }?.let { "Shed $it" }).joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall,
                        color = shed.textDim,
                    )
                }
                if (ws.policy == Policy.View) {
                    Icon(Icons.Default.VisibilityOff, null, tint = shed.textDim)
                    HSpace(4)
                    Text(stringResource(R.string.workspace_view_only), style = MaterialTheme.typography.labelSmall, color = shed.textDim)
                }
                if (canChange) {
                    IconButton(onClick = { newBench = true }) { Icon(Icons.Default.Add, stringResource(R.string.bench_new)) }
                }
            }
            state?.limits?.let {
                LimitBars(it, Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            }
            if (state == null) {
                Text(
                    stringResource(R.string.workspace_no_state),
                    color = shed.textDim,
                    style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.padding(16.dp),
                )
            } else {
                if (state.benches.isEmpty()) {
                    Text(
                        stringResource(R.string.workspace_no_benches),
                        color = shed.textDim,
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                    )
                }
                for (bench in state.benches) {
                    BenchRow(bench, state.home ?: "", benchMenu(running = true, canChange, bench.parked == true), onClick = { nav.navigate(Routes.bench(ws.id, bench.id)) }) {
                        when (it) {
                            BenchMenu.Rename -> { renameFrom = bench.name; renaming = BenchRef.Running(bench.id) }
                            BenchMenu.Park, BenchMenu.Unpark -> park(BenchRef.Running(bench.id), it == BenchMenu.Park)
                            BenchMenu.Close -> closing = bench
                            else -> nav.navigate(Routes.bench(ws.id, bench.id))
                        }
                    }
                }
                val listed = listedClosed(state.closed, hideParked)
                val hidden = state.closed.size - listed.size
                if (listed.isNotEmpty() || hidden > 0) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        if (listed.isNotEmpty()) {
                            TextButton(onClick = { showClosed = !showClosed }, modifier = Modifier.padding(horizontal = 4.dp)) {
                                Icon(if (showClosed) Icons.Default.ExpandLess else Icons.Default.ExpandMore, null)
                                HSpace(4)
                                Text(pluralStringResource(R.plurals.workspace_closed, listed.size, listed.size))
                            }
                        }
                        if (hidden > 0) {
                            Text(
                                pluralStringResource(R.plurals.workspace_parked_hidden, hidden, hidden),
                                style = MaterialTheme.typography.bodySmall,
                                color = shed.textDim,
                                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                            )
                        }
                    }
                    if (showClosed) {
                        for (closed in listed) {
                            ClosedRow(closed, state.home ?: "", benchMenu(running = false, canChange, closed.parked == true), onClick = { nav.navigate(Routes.closed(ws.id, closed.name)) }) {
                                when (it) {
                                    BenchMenu.Load -> load(closed.name, false)
                                    BenchMenu.LoadStart -> load(closed.name, true)
                                    BenchMenu.Rename -> { renameFrom = closed.name; renaming = BenchRef.Closed(closed.name) }
                                    BenchMenu.Park, BenchMenu.Unpark -> park(BenchRef.Closed(closed.name), it == BenchMenu.Park)
                                    else -> nav.navigate(Routes.closed(ws.id, closed.name))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if (newBench) {
        TextDialog(
            title = stringResource(R.string.bench_new),
            initial = "",
            label = stringResource(R.string.bench_name_optional),
            confirm = stringResource(R.string.create),
            allowEmpty = true,
            onConfirm = { name ->
                runner.run {
                    val reply = session.socket.call(ws.id, Call.NewBench(NewBench(name.ifBlank { null }, null)))
                    if (reply is Reply.Bench) nav.navigate(Routes.bench(ws.id, reply.content))
                }
            },
            onDismiss = { newBench = false },
        )
    }
    renaming?.let { ref ->
        TextDialog(
            title = stringResource(R.string.bench_rename),
            initial = renameFrom,
            confirm = stringResource(R.string.rename),
            onConfirm = { runner.run { session.socket.call(ws.id, Call.RenameBench(RenameBench(ref, it))) } },
            onDismiss = { renaming = null },
        )
    }
    closing?.let { bench ->
        ConfirmDialog(
            title = stringResource(R.string.bench_close_title, bench.name),
            text = stringResource(R.string.bench_close_text),
            confirm = stringResource(R.string.bench_close),
            onConfirm = { runner.run { session.socket.call(ws.id, Call.CloseBench(BenchOnly(bench.id))) } },
            onDismiss = { closing = null },
        )
    }
}

/** A row's tap and long press (its menu, with a buzz). */
@Composable
private fun Modifier.rowPress(label: String, onClick: () -> Unit, onLongPress: () -> Unit): Modifier {
    val haptics = LocalHapticFeedback.current
    return combinedClickable(
        onLongClickLabel = label,
        onLongClick = {
            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
            onLongPress()
        },
        onClick = onClick,
    )
}

@Composable
private fun BenchRow(bench: Bench, home: String, menu: List<BenchMenu>, onClick: () -> Unit, onMenu: (BenchMenu) -> Unit) {
    val shed = LocalShed.current
    val parked = bench.parked == true
    // Parked: quieter, by colour (never alpha on the whole row), with its mark.
    val color = benchColor(bench.color).let { if (parked) it.copy(alpha = 0.45f) else it }
    val (working, waiting) = aiCounts(bench)
    var open by remember { mutableStateOf(false) }
    Box {
    ChoiceMenu(open, menu, onDismiss = { open = false }, onPick = onMenu)
    Row(
        Modifier
            .fillMaxWidth()
            .rowPress(stringResource(R.string.more), onClick) { open = true }
            .padding(horizontal = 16.dp, vertical = 8.dp)
            .height(androidx.compose.foundation.layout.IntrinsicSize.Min),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.width(4.dp).fillMaxHeight().clip(RoundedCornerShape(2.dp)).background(color))
        HSpace(12)
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    bench.name,
                    fontWeight = FontWeight.Medium,
                    color = if (parked) shed.textDim else shed.ink(color),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                bench.badge?.takeIf { it.isNotEmpty() }?.let {
                    HSpace(6)
                    Chip(it, color)
                }
                if (parked) {
                    HSpace(6)
                    ParkedMark()
                }
            }
            Text(
                pluralStringResource(R.plurals.bench_tabs, bench.tabs.size, bench.tabs.size) + " · " + tildePath(bench.cwd, home),
                style = MaterialTheme.typography.bodySmall,
                color = shed.textDim,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (waiting > 0) {
            HSpace(6)
            Chip(pluralStringResource(R.plurals.ai_waiting_count, waiting, waiting), shed.warn, filled = true)
        }
        if (working > 0) {
            HSpace(6)
            Chip(pluralStringResource(R.plurals.ai_working_count, working, working), shed.accent)
        }
    }
    }
}

@Composable
private fun ClosedRow(bench: ClosedBench, home: String, menu: List<BenchMenu>, onClick: () -> Unit, onMenu: (BenchMenu) -> Unit) {
    val shed = LocalShed.current
    val context = LocalContext.current
    val color = benchColor(bench.color)
    var open by remember { mutableStateOf(false) }
    Box {
    ChoiceMenu(open, menu, onDismiss = { open = false }, onPick = onMenu)
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).rowPress(stringResource(R.string.more), onClick) { open = true }.padding(horizontal = 16.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Dot(color.copy(alpha = if (bench.parked == true) 0.3f else 0.6f))
        HSpace(12)
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(bench.name, color = shed.textDim, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                if (bench.parked == true) {
                    HSpace(6)
                    ParkedMark()
                }
            }
            Text(
                tildePath(bench.cwd, home) + " · " + ago(context, bench.saved.toLong()),
                style = MaterialTheme.typography.bodySmall,
                color = shed.textDim,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
    }
    VSpace(0)
}
