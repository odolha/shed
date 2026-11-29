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
