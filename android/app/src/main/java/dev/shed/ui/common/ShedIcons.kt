package dev.shed.ui.common

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

/** Shed's own icons the Material set has no match for, drawn as the desktop's (`assets/icons/ui`: 24×24, 1.75 stroke). */
object ShedIcons {
    private const val SIGN = "M7.5,4H16.5A3.5,3.5 0,0 1,20 7.5V16.5A3.5,3.5 0,0 1,16.5 20H7.5A3.5,3.5 0,0 1,4 16.5V7.5A3.5,3.5 0,0 1,7.5 4Z " +
        "M10,16.5V7.5H13A2.75,2.75 0,0 1,13 13H10"

    /** A parking sign (`park.svg`): Park, and a parked bench's mark. */
    val Park: ImageVector by lazy { stroked("Park", SIGN) }

    /** The parking sign struck through (`park-off.svg`): Unpark, "Hide parked benches". */
    val ParkOff: ImageVector by lazy { stroked("ParkOff", "$SIGN M3,3L21,21") }

    private const val SUITE_BACK = "M8,9V6a2,2 0,0 1,2 -2h9a2,2 0,0 1,2 2v7a2,2 0,0 1,-2 2h-3"
    private const val SUITE_FRONT = "M5,9H14A2,2 0,0 1,16 11V18A2,2 0,0 1,14 20H5A2,2 0,0 1,3 18V11A2,2 0,0 1,5 9Z"

    /** Two benches, one behind the other (`suite.svg`): a suite. */
    val Suite: ImageVector by lazy { stroked("Suite", "$SUITE_FRONT M3,12.5H16 $SUITE_BACK") }

    /** A suite with a tick (`suite-only.svg`): "This suite only". */
    val SuiteOnly: ImageVector by lazy { stroked("SuiteOnly", "$SUITE_FRONT M6.5,14.75l2,2 4,-4 $SUITE_BACK") }

    private fun stroked(name: String, path: String): ImageVector =
        ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f)
            .addPath(
                pathData = addPathNodes(path),
                stroke = SolidColor(Color.Black),
                strokeLineWidth = 1.75f,
                strokeLineCap = StrokeCap.Round,
                strokeLineJoin = StrokeJoin.Round,
            )
            .build()
}
