package dev.shed

import dev.shed.api.ApiError
import dev.shed.api.ErrorCode
import dev.shed.api.FileBytes
import dev.shed.api.MAX_FILE_CHUNK
import dev.shed.data.DownloadSink
import dev.shed.data.FileChangedException
import dev.shed.data.downloadName
import dev.shed.data.downloadTo
import dev.shed.data.retrying
import dev.shed.net.ApiException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.util.Base64
import kotlinx.coroutines.CancellationException

/** Downloads: pieces put together in a file, never more than a piece at a time; a partial file never stays. */
class DownloadTest {
    @get:Rule val tmp = TemporaryFolder()

    private val chunk = MAX_FILE_CHUNK.toInt()

    /** Files in a folder, as Downloads would keep them. */
    private inner class FolderSink : DownloadSink {
        val made = mutableListOf<File>()
        var finished = 0
        override fun create(name: String, mediaType: String): DownloadSink.Target {
            val f = File(tmp.root, name).also { made += it }
            return DownloadSink.Target(f.toURI().toString(), f.outputStream())
        }
        override fun finish(target: DownloadSink.Target): String {
            finished++
            return File(java.net.URI(target.uri)).name
        }
        override fun discard(target: DownloadSink.Target) {
            File(java.net.URI(target.uri)).delete()
        }
    }

    /** A workspace answering pieces of [file], as the link does; [modified] per call. */
    private class Workspace(val file: ByteArray, val mediaType: String = "application/pdf", val modified: (Int) -> Double = { 1.0 }) {
        var calls = 0
        val asked = mutableListOf<Int>()
        suspend fun fetch(offset: Long, len: Int): FileBytes {
            val n = calls++
            asked += len
            yield()
            val from = offset.toInt()
            val to = minOf(from + len, file.size)
            val data = Base64.getEncoder().encodeToString(file.copyOfRange(from, to))
            return FileBytes(data, offset.toDouble(), file.size.toDouble(), modified(n), mediaType, to >= file.size)
        }
    }

    private fun bytes(n: Int) = ByteArray(n) { (it % 251).toByte() }

    @Test
    fun piecesMakeTheFile() = runBlocking {
        for (size in listOf(2 * chunk + 12_345, chunk, 3 * chunk, 0, 1)) {
            val sink = FolderSink()
            val ws = Workspace(bytes(size))
            var last = -1L
            val done = downloadTo(sink, "manual-$size.pdf", ws::fetch) { got, total ->
                assertEquals(size.toLong(), total)
                assertTrue(got > last)
                last = got
            }
            assertArrayEquals("size $size", bytes(size), File(tmp.root, "manual-$size.pdf").readBytes())
            assertEquals("manual-$size.pdf", done.name)
            assertEquals("application/pdf", done.mediaType)
            assertEquals(size.toLong(), done.size)
            // A whole number of pieces ends with the last of them, not an empty one after.
            assertEquals("size $size", maxOf(1, (size + chunk - 1) / chunk), ws.calls)
            assertTrue(ws.asked.all { it == chunk })
            assertEquals(1, sink.finished)
        }
    }

    @Test
    fun aFileThatChangesIsNotKept() = runBlocking {
        val sink = FolderSink()
        val ws = Workspace(bytes(2 * chunk + 10), modified = { if (it == 0) 1.0 else 2.0 })
        try {
            downloadTo(sink, "a.bin", ws::fetch)
            fail("a changed file downloads")
        } catch (_: FileChangedException) {
        }
        assertFalse(File(tmp.root, "a.bin").exists())
        assertEquals(0, sink.finished)
    }

    @Test
    fun anErrorOrCancelLeavesNothing() = runBlocking {
        val sink = FolderSink()
        val file = bytes(3 * chunk)
        var n = 0
        try {
            downloadTo(sink, "b.bin", { offset, len ->
                if (n++ == 1) throw ApiException(ApiError(ErrorCode.NotFound, "gone"))
                Workspace(file).fetch(offset, len)
            })
            fail("no error")
        } catch (e: ApiException) {
            assertEquals(ErrorCode.NotFound, e.code)
        }
        assertFalse(File(tmp.root, "b.bin").exists())

        // Cancelled while waiting for the second piece.
        val waiting = CompletableDeferred<Unit>()
        val never = CompletableDeferred<FileBytes>()
        var calls = 0
        val job = async {
            downloadTo(sink, "c.bin", { offset, len ->
                if (calls++ == 0) Workspace(file).fetch(offset, len) else { waiting.complete(Unit); never.await() }
            })
        }
        waiting.await()
        assertTrue(File(tmp.root, "c.bin").exists())
        job.cancel()
        try {
            job.await()
            fail("not cancelled")
        } catch (_: CancellationException) {
        }
        assertFalse("the partial file goes", File(tmp.root, "c.bin").exists())
        assertEquals(0, sink.finished)
    }

    @Test
    fun aDroppedConnectionIsTriedAgain() = runBlocking {
        var n = 0
        val answer = retrying(pauseMs = 1) {
            if (n++ < 2) throw ApiException.of(ErrorCode.Offline, "disconnected")
            "piece"
        }
        assertEquals("piece", answer)
        // Not what retrying cannot help.
        n = 0
        try {
            retrying(pauseMs = 1) { n++; throw ApiException.of(ErrorCode.Invalid, "too large") }
        } catch (e: ApiException) {
            assertEquals(ErrorCode.Invalid, e.code)
        }
        assertEquals(1, n)
    }

    @Test
    fun namesFromPaths() {
        assertEquals("manual.pdf", downloadName("docs/manual.pdf"))
        assertEquals("a.zip", downloadName("a.zip"))
    }
}
