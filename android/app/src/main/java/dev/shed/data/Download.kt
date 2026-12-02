package dev.shed.data

import dev.shed.net.ApiException
import dev.shed.api.ErrorCode
import dev.shed.api.FileBytes
import dev.shed.api.MAX_FILE_CHUNK
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import java.io.IOException
import java.io.OutputStream
import java.util.Base64
import kotlin.coroutines.coroutineContext

/** The file changed on the workspace between two of its pieces: what came would not fit together. */
class FileChangedException : IOException("the file changed while it was downloading")

/**
 * Where a download is written: a new file, made once the first piece says
 * what the file is, then made visible ([finish]) or removed ([discard]).
 */
interface DownloadSink {
    fun create(name: String, mediaType: String): Target

    /** The file is whole: show it to the phone's other apps; answers its name as kept. */
    fun finish(target: Target): String

    fun discard(target: Target)

    /** A file being written: where it is (a `content:` or `file:` URI) and its stream. */
    class Target(val uri: String, val out: OutputStream)
}

/**
 * Fetches a project file's pieces (`ReadFileBytes`, [MAX_FILE_CHUNK] at a
 * time) from the start until one is `done`, writing each to the stream
 * [open] gives once the first has said what the file is, so no more than a
 * piece is ever in memory. Every piece must be from the same version of the
 * file as the first (size and last change), else [FileChangedException].
 * Answers the first piece (size, type). Cancelling stops between pieces.
 */
suspend fun fetchPieces(
    fetch: suspend (offset: Long, len: Int) -> FileBytes,
    open: (first: FileBytes) -> OutputStream,
    progress: (done: Long, size: Long) -> Unit = { _, _ -> },
): FileBytes {
    var first: FileBytes? = null
    var out: OutputStream? = null
    var offset = 0L
    while (true) {
        coroutineContext.ensureActive()
        val piece = fetch(offset, MAX_FILE_CHUNK.toInt())
        if (piece.offset.toLong() != offset) throw IOException("the workspace sent a piece from elsewhere in the file")
        val f = first ?: piece.also { first = it }
        if (piece.size != f.size || piece.modified != f.modified) throw FileChangedException()
        val bytes = Base64.getDecoder().decode(piece.data)
        val stream = out ?: open(f).also { out = it }
        stream.write(bytes)
        offset += bytes.size
        progress(offset, f.size.toLong())
        if (piece.done) {
            stream.flush()
            return f
        }
        if (bytes.isEmpty()) throw IOException("the workspace sent an empty piece before the end")
    }
}

/** A call tried again (after a pause) while the connection is down or slow, a few times. */
suspend fun <T> retrying(attempts: Int = 3, pauseMs: Long = 2_000, call: suspend () -> T): T {
    var left = attempts
    while (true) {
        try {
            return call()
        } catch (e: ApiException) {
            left--
            if (left <= 0 || (e.error.code != ErrorCode.Offline && e.error.code != ErrorCode.Timeout)) throw e
            delay(pauseMs)
        }
    }
}

/**
 * A file downloaded whole into [sink], removed again if anything goes wrong
 * or the download is cancelled. Answers its name as kept, its URI and type.
 */
suspend fun downloadTo(
    sink: DownloadSink,
    name: String,
    fetch: suspend (offset: Long, len: Int) -> FileBytes,
    progress: (done: Long, size: Long) -> Unit = { _, _ -> },
): Downloaded {
    var target: DownloadSink.Target? = null
    try {
        val first = fetchPieces(fetch, { f -> sink.create(name, f.mediaType).also { target = it }.out }, progress)
        val t = target!!
        t.out.close()
        return Downloaded(sink.finish(t), t.uri, first.mediaType, first.size.toLong())
    } catch (e: Throwable) {
        target?.let { t ->
            runCatching { t.out.close() }
            runCatching { sink.discard(t) }
        }
        throw e
    }
}

/** A finished download: its name as kept, where it is, its type and size. */
data class Downloaded(val name: String, val uri: String, val mediaType: String, val size: Long)

/** The name a project path downloads as: its last part. */
fun downloadName(path: String): String = path.trimEnd('/').substringAfterLast('/').ifEmpty { "download" }
