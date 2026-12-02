package dev.shed.ui.project

import android.content.ActivityNotFoundException
import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import androidx.core.net.toUri
import android.os.Environment
import android.provider.MediaStore
import android.text.format.Formatter
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.OpenInNew
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.outlined.InsertDriveFile
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.shed.R
import dev.shed.api.Call
import dev.shed.api.ReadFileBytes
import dev.shed.api.Reply
import dev.shed.data.DownloadSink
import dev.shed.data.FileChangedException
import dev.shed.data.downloadName
import dev.shed.data.downloadTo
import dev.shed.data.retrying
import dev.shed.net.ApiException
import dev.shed.net.NexusSocket
import dev.shed.ui.common.HSpace
import dev.shed.ui.common.errorText
import dev.shed.ui.theme.LocalShed
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import java.io.IOException

/** A project file's download, as the screens show it. */
sealed interface DownloadState {
    val name: String

    data class Running(override val name: String, val done: Long, val size: Long?) : DownloadState
    data class Done(override val name: String, val uri: String, val mediaType: String, val size: Long) : DownloadState
    data class Failed(override val name: String, val message: String) : DownloadState
}

/** Which file of which project tab. */
data class DownloadKey(val ws: String, val tab: String, val path: String)

/**
 * Project files being downloaded, and those done or failed (until
 * dismissed). Downloads run in a scope of their own, so they go on while the
 * user moves between screens; while the app is in the background the
 * connection closes after a minute, and a download still going then fails
 * (its partial file removed).
 */
object Downloads {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val _states = MutableStateFlow<Map<DownloadKey, DownloadState>>(emptyMap())
    val states: StateFlow<Map<DownloadKey, DownloadState>> = _states.asStateFlow()
    private val jobs = java.util.concurrent.ConcurrentHashMap<DownloadKey, Job>()

    /** Where files go: the phone's Downloads (tests write to a folder instead). */
    var sink: (Context) -> DownloadSink = { MediaStoreDownloads(it.contentResolver) }

    fun start(context: Context, socket: NexusSocket, key: DownloadKey) {
        if (_states.value[key] is DownloadState.Running) return
        val app = context.applicationContext
        val sink = sink(app)
        val name = downloadName(key.path)
        _states.update { it + (key to DownloadState.Running(name, 0, null)) }
        val job = scope.launch(start = CoroutineStart.LAZY) {
            val result = try {
                val done = downloadTo(sink, name, fetch = { offset, len ->
                    retrying {
                        val call = Call.ReadFileBytes(ReadFileBytes(key.tab, key.path, offset.toDouble(), len.toUInt()))
                        (socket.call(key.ws, call, timeoutMs = 90_000) as? Reply.FileBytes)?.content
                            ?: throw IOException("the workspace did not send the file")
                    }
                }) { got, size -> progress(key, DownloadState.Running(name, got, size)) }
                DownloadState.Done(done.name, done.uri, done.mediaType, done.size)
            } catch (e: CancellationException) {
                _states.update { it - key }
                throw e
            } catch (e: FileChangedException) {
                DownloadState.Failed(name, app.getString(R.string.download_changed))
            } catch (e: ApiException) {
                DownloadState.Failed(name, errorText(app, e))
            } catch (e: Exception) {
                DownloadState.Failed(name, errorText(app, e))
            } finally {
                jobs.remove(key, coroutineContext.job)
            }
            _states.update { it + (key to result) }
        }
        jobs[key] = job
        job.start()
    }

    /** Stops a download (its partial file is removed). */
    fun cancel(key: DownloadKey) {
        jobs.remove(key)?.cancel()
        _states.update { it - key }
    }

    /** Forgets a finished or failed download (the file stays in Downloads). */
    fun dismiss(key: DownloadKey) {
        if (_states.value[key] !is DownloadState.Running) _states.update { it - key }
    }

    /** Progress, from the IO thread: a download cancelled meanwhile says no more. */
    private fun progress(key: DownloadKey, state: DownloadState.Running) {
        _states.update { if (it[key] is DownloadState.Running) it + (key to state) else it }
    }
}

/**
 * The phone's Downloads folder through MediaStore (Android 10 and later: no
 * permission asked). The file is pending, hidden from other apps, until
 * whole; MediaStore picks another name if one is taken (`report (1).pdf`).
 */
class MediaStoreDownloads(private val resolver: ContentResolver) : DownloadSink {
    override fun create(name: String, mediaType: String): DownloadSink.Target {
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            put(MediaStore.Downloads.MIME_TYPE, mediaType)
            put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS)
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: throw IOException("Downloads would not take the file")
        val out = try {
            resolver.openOutputStream(uri) ?: throw IOException("Downloads would not open the file")
        } catch (e: Exception) {
            resolver.delete(uri, null, null)
            throw e
        }
        return DownloadSink.Target(uri.toString(), out.buffered(256 * 1024))
    }

    override fun finish(target: DownloadSink.Target): String {
        val uri = target.uri.toUri()
        resolver.update(uri, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
        return resolver.query(uri, arrayOf(MediaStore.Downloads.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        } ?: "download"
    }

    override fun discard(target: DownloadSink.Target) {
        resolver.delete(target.uri.toUri(), null, null)
    }
}

/** Opens a downloaded file in the app the phone has for its type; false if none does. */
fun openDownloaded(context: Context, uri: String, mediaType: String): Boolean {
    val intent = Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri.toUri(), mediaType)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
    return try {
        context.startActivity(intent)
        true
    } catch (_: ActivityNotFoundException) {
        false
    }
}

/** `3.1 MB`, as the phone says sizes. */
fun sizeText(context: Context, bytes: Long): String = Formatter.formatShortFileSize(context, bytes)

/**
 * A file the phone cannot show (binary, too large): what it is, and
 * Download, then its progress, then Open.
 */
@Composable
fun CannotShow(note: String, size: Long, key: DownloadKey, onDownload: () -> Unit, onOpen: (DownloadState.Done) -> Unit) {
    val shed = LocalShed.current
    val context = LocalContext.current
    val state by Downloads.states.collectAsState()
    Column(
        Modifier.fillMaxSize().padding(32.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(Icons.Outlined.InsertDriveFile, null, tint = shed.textDim, modifier = Modifier.size(40.dp))
        Spacer(Modifier.height(12.dp))
        Text(note, color = shed.textDim, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center)
        if (size > 0) Text(sizeText(context, size), color = shed.textDim, style = MaterialTheme.typography.bodySmall)
        Spacer(Modifier.height(16.dp))
        when (val s = state[key]) {
            is DownloadState.Running -> {} // the row at the bottom shows its progress
            is DownloadState.Done -> FilledTonalButton(onClick = { onOpen(s) }) {
                Icon(Icons.AutoMirrored.Filled.OpenInNew, null, Modifier.size(18.dp))
                HSpace(8)
                Text(stringResource(R.string.open))
            }
            else -> FilledTonalButton(onClick = onDownload) {
                Icon(Icons.Default.Download, null, Modifier.size(18.dp))
                HSpace(8)
                Text(stringResource(R.string.download))
            }
        }
    }
}

/** A project tab's downloads, one row each: progress and Cancel, or done and Open, or why it failed. */
@Composable
fun DownloadRows(ws: String, tab: String, onOpen: (DownloadState.Done) -> Unit) {
    val shed = LocalShed.current
    val context = LocalContext.current
    val states by Downloads.states.collectAsState()
    val mine = states.filterKeys { it.ws == ws && it.tab == tab }
    if (mine.isEmpty()) return
    Column(Modifier.fillMaxWidth().background(shed.surface)) {
        for ((key, s) in mine) {
            Column(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, top = 4.dp, bottom = 4.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    val text = when (s) {
                        is DownloadState.Running -> stringResource(
                            R.string.download_running,
                            s.name,
                            s.size?.let { stringResource(R.string.download_of, sizeText(context, s.done), sizeText(context, it)) } ?: "",
                        )
                        is DownloadState.Done -> stringResource(R.string.download_done, s.name)
                        is DownloadState.Failed -> stringResource(R.string.download_failed, s.name, s.message)
                    }
                    Text(
                        text,
                        color = if (s is DownloadState.Failed) shed.danger else shed.text,
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    when (s) {
                        is DownloadState.Running -> TextButton(onClick = { Downloads.cancel(key) }) { Text(stringResource(R.string.cancel)) }
                        is DownloadState.Done -> {
                            TextButton(onClick = { onOpen(s) }) { Text(stringResource(R.string.open)) }
                            IconButton(onClick = { Downloads.dismiss(key) }) { Icon(Icons.Default.Close, stringResource(R.string.close), tint = shed.textDim) }
                        }
                        is DownloadState.Failed -> IconButton(onClick = { Downloads.dismiss(key) }) { Icon(Icons.Default.Close, stringResource(R.string.close), tint = shed.textDim) }
                    }
                }
                if (s is DownloadState.Running) {
                    val size = s.size
                    if (size != null && size > 0) {
                        LinearProgressIndicator(progress = { (s.done.toFloat() / size).coerceIn(0f, 1f) }, Modifier.fillMaxWidth().padding(end = 12.dp, bottom = 4.dp), color = shed.accent)
                    } else {
                        LinearProgressIndicator(Modifier.fillMaxWidth().padding(end = 12.dp, bottom = 4.dp), color = shed.accent)
                    }
                }
            }
        }
    }
}
