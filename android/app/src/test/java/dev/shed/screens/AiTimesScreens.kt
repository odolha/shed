package dev.shed.screens

import androidx.compose.foundation.layout.Column
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import dev.shed.data.ThemeChoice
import dev.shed.ui.ai.AssistantEntry
import dev.shed.ui.ai.NoticeEntry
import dev.shed.ui.common.clock
import dev.shed.ui.common.nowSeconds
import dev.shed.ui.theme.ShedTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Claude's answers and notices keep their times out of the way: a tap shows when. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-xxhdpi")
class AiTimesScreens {
    @get:Rule val compose = createComposeRule()

    @Test
    fun aTapShowsWhen() {
        val now = nowSeconds()
        val said = now - 180
        val done = now - 7200
        compose.setContent {
            ShedTheme(ThemeChoice.Light) {
                Column {
                    AssistantEntry("Fixed: the cookie is renewed.", said)
                    NoticeEntry("Done in 12 s", false, done)
                }
            }
        }
        compose.onNodeWithText("3 min ago", substring = true).assertDoesNotExist()
        compose.onNodeWithText("Fixed: the cookie is renewed.").performClick()
        compose.onNodeWithText("${clock(said)} · 3 min ago").assertExists()
        compose.onNodeWithText("Fixed: the cookie is renewed.").performClick()
        compose.onNodeWithText("3 min ago", substring = true).assertDoesNotExist()
        // Past the hour: the time alone.
        compose.onNodeWithText("Done in 12 s").performClick()
        compose.onNodeWithText("Done in 12 s · ${clock(done)}").assertExists()
    }
}
