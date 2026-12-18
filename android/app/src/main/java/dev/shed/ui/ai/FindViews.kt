package dev.shed.ui.ai

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconToggleButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import dev.shed.R
import dev.shed.ui.theme.LocalShed

/** Find's state for the entries drawn (to bring the current match into view); `null` outside an AI tab's conversation. */
val LocalFind = compositionLocalOf<FindState?> { null }

/** How matches look: all of them, and the current one (stronger). */
@Composable
fun findStyles(): Pair<SpanStyle, SpanStyle> {
    val shed = LocalShed.current
    return remember(shed) {
        SpanStyle(background = shed.accent.copy(alpha = 0.28f)) to SpanStyle(background = shed.accent.copy(alpha = 0.7f))
    }
}

/** [text] with [marks]' matches marked (as it is without). */
@Composable
fun rememberMarked(text: String, marks: FindMarks?): AnnotatedString {
    val (all, now) = findStyles()
    return remember(text, marks, all, now) { if (marks == null) AnnotatedString(text) else markText(text, marks, all, now) }
}

/** A text's part in bringing the current match into view: a modifier for it and its `onTextLayout`. */
class Reveal(val modifier: Modifier, val onLayout: (TextLayoutResult) -> Unit)

private val NoReveal = Reveal(Modifier) {}

/**
 * For a text that may hold the current match ([FIND_CURRENT]): once the
 * conversation has scrolled to its entry ([FindState.revealPending]), the
 * match itself is brought into view (within a long answer, or a code block
 * scrolled sideways).
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun rememberReveal(text: AnnotatedString): Reveal {
    val find = LocalFind.current ?: return NoReveal
    val at = remember(text) { text.getStringAnnotations(FIND_CURRENT, 0, text.length).firstOrNull() } ?: return NoReveal
    val requester = remember { BringIntoViewRequester() }
    val layout = remember { mutableStateOf<TextLayoutResult?>(null) }
    LaunchedEffect(find.revealPending, layout.value, at.start, at.end) {
        val l = layout.value ?: return@LaunchedEffect
        if (!find.revealPending) return@LaunchedEffect
        find.revealPending = false
        val box = runCatching {
            val a = l.getBoundingBox(at.start.coerceIn(0, l.layoutInput.text.length - 1))
            val b = l.getBoundingBox((at.end - 1).coerceIn(0, l.layoutInput.text.length - 1))
            Rect(minOf(a.left, b.left), minOf(a.top, b.top), maxOf(a.right, b.right), maxOf(a.bottom, b.bottom))
        }.getOrNull() ?: return@LaunchedEffect
        // Some room around it, so it is not stuck to an edge.
        requester.bringIntoView(box.inflate(box.height * 2))
    }
    return remember(requester) { Reveal(Modifier.bringIntoViewRequester(requester)) { if (layout.value !== it) layout.value = it } }
}

/**
 * Find in the conversation, above it: the query (focused, the keyboard's
 * Search goes to the next match), "3 of 12", case, previous and next
 * (round at the ends), close.
 */
@Composable
fun FindBar(find: FindState) {
    val shed = LocalShed.current
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    LaunchedEffect(find.asked) {
        runCatching { focus.requestFocus() }
        keyboard?.show()
    }
    val count = find.matches.size
    Row(
        Modifier.fillMaxWidth().background(shed.surface).padding(start = 8.dp, end = 2.dp, top = 2.dp, bottom = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        OutlinedTextField(
            value = find.query,
            onValueChange = { find.query = it.take(MAX_FIND_QUERY) },
            placeholder = { Text(stringResource(R.string.ai_find_placeholder), maxLines = 1) },
            leadingIcon = { Icon(Icons.Default.Search, null, Modifier.size(20.dp)) },
            suffix = {
                if (find.query.isNotEmpty()) {
                    Text(
                        if (count == 0) stringResource(R.string.ai_find_none) else stringResource(R.string.ai_find_count, find.current + 1, count),
                        color = if (count == 0) shed.danger else shed.textDim,
                        style = MaterialTheme.typography.labelMedium,
                    )
                }
            },
            singleLine = true,
            textStyle = MaterialTheme.typography.bodyMedium,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { find.next() }),
            modifier = Modifier.weight(1f).focusRequester(focus),
        )
        val caseLabel = stringResource(R.string.ai_find_case)
        IconToggleButton(
            checked = find.caseSensitive,
            onCheckedChange = { find.caseSensitive = it },
            modifier = Modifier.size(40.dp).semantics { contentDescription = caseLabel },
        ) {
            Text(
                stringResource(R.string.ai_find_case_mark),
                color = if (find.caseSensitive) shed.ink(shed.accent) else shed.textDim,
                fontWeight = if (find.caseSensitive) FontWeight.Bold else FontWeight.Normal,
                style = MaterialTheme.typography.labelLarge,
            )
        }
        IconButton(onClick = { find.previous() }, enabled = count > 0, modifier = Modifier.size(40.dp)) {
            Icon(Icons.Default.KeyboardArrowUp, stringResource(R.string.ai_find_previous))
        }
        IconButton(onClick = { find.next() }, enabled = count > 0, modifier = Modifier.size(40.dp)) {
            Icon(Icons.Default.KeyboardArrowDown, stringResource(R.string.ai_find_next))
        }
        IconButton(onClick = { find.close() }, modifier = Modifier.size(40.dp)) {
            Icon(Icons.Default.Close, stringResource(R.string.ai_find_close))
        }
    }
}
