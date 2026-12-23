package io.github.jibrilfr.navette.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringArrayResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.jibrilfr.navette.R

/** The icons to compare with those of the other device, given by their positions in the protocol. */
@Composable
fun CheckIcons(
    icons: ByteArray,
    modifier: Modifier = Modifier,
) {
    val names = stringArrayResource(R.array.check_icons)
    Frame(modifier) {
        Row(Modifier.fillMaxWidth().padding(12.dp, 24.dp)) {
            icons.map(Byte::toInt).forEach { icon ->
                Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
                    Image(painterResource(PICTURES[icon]), null, Modifier.size(56.dp))
                    Text(names[icon], style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center)
                }
            }
        }
    }
}

/** In the order of the protocol: see `core/src/icons.rs`. */
private val PICTURES =
    listOf(
        R.drawable.check_star,
        R.drawable.check_heart,
        R.drawable.check_sun,
        R.drawable.check_cloud,
        R.drawable.check_fire,
        R.drawable.check_snowflake,
        R.drawable.check_rainbow,
        R.drawable.check_umbrella,
        R.drawable.check_tree,
        R.drawable.check_cactus,
        R.drawable.check_sunflower,
        R.drawable.check_mushroom,
        R.drawable.check_apple,
        R.drawable.check_banana,
        R.drawable.check_strawberry,
        R.drawable.check_carrot,
        R.drawable.check_cheese,
        R.drawable.check_pizza,
        R.drawable.check_ice_cream,
        R.drawable.check_cake,
        R.drawable.check_cup,
        R.drawable.check_cat,
        R.drawable.check_fish,
        R.drawable.check_elephant,
        R.drawable.check_penguin,
        R.drawable.check_butterfly,
        R.drawable.check_turtle,
        R.drawable.check_snail,
        R.drawable.check_octopus,
        R.drawable.check_giraffe,
        R.drawable.check_house,
        R.drawable.check_tent,
        R.drawable.check_bicycle,
        R.drawable.check_car,
        R.drawable.check_airplane,
        R.drawable.check_sailboat,
        R.drawable.check_rocket,
        R.drawable.check_key,
        R.drawable.check_scissors,
        R.drawable.check_hammer,
        R.drawable.check_magnet,
        R.drawable.check_light_bulb,
        R.drawable.check_alarm_clock,
        R.drawable.check_bell,
        R.drawable.check_computer,
        R.drawable.check_telephone,
        R.drawable.check_camera,
        R.drawable.check_headphones,
        R.drawable.check_guitar,
        R.drawable.check_trumpet,
        R.drawable.check_drum,
        R.drawable.check_book,
        R.drawable.check_pencil,
        R.drawable.check_envelope,
        R.drawable.check_folder,
        R.drawable.check_gift,
        R.drawable.check_balloon,
        R.drawable.check_crown,
        R.drawable.check_glasses,
        R.drawable.check_boot,
        R.drawable.check_football,
        R.drawable.check_dice,
        R.drawable.check_puzzle,
        R.drawable.check_anchor,
    )
