package io.github.jibrilfr.navette.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.jibrilfr.navette.R

private const val CLOUDFLARE_SIGN_UP = "https://dash.cloudflare.com/sign-up"
private const val GITHUB_SIGN_UP = "https://github.com/signup"

/** From there, two buttons with their logos fit next to each other. Larger texts need more. */
private val wide = 350.dp

/** The two ways to put a relay on Cloudflare, and what each one means. */
@Composable
internal fun RelayWays(
    isWithGitHub: Boolean,
    onChange: (isWithGitHub: Boolean) -> Unit,
    isEnabled: Boolean,
) {
    val palette = LocalPalette.current
    val colors =
        SegmentedButtonDefaults.colors(
            activeContainerColor = palette.ink,
            activeContentColor = palette.background,
            activeBorderColor = palette.ink,
            inactiveContainerColor = palette.surface,
            inactiveContentColor = palette.ink,
            inactiveBorderColor = palette.ink,
        )
    val ways = listOf(R.string.way_cloudflare, R.string.way_github)
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().height(IntrinsicSize.Max)) {
        ways.forEachIndexed { place, name ->
            val isChosen = isWithGitHub == (place > 0)
            SegmentedButton(
                isChosen,
                { onChange(place > 0) },
                SegmentedButtonDefaults.itemShape(place, ways.size),
                Modifier.fillMaxHeight().heightIn(min = 48.dp),
                enabled = isEnabled,
                colors = colors,
                icon = {},
            ) {
                Text(stringResource(name), textAlign = TextAlign.Center, style = MaterialTheme.typography.labelMedium)
            }
        }
    }
    Explanation(if (isWithGitHub) R.string.way_github_text else R.string.way_cloudflare_text)
}

/** Where to create the accounts that this way needs. */
@Composable
internal fun Accounts(isWithGitHub: Boolean) =
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
        Explanation(R.string.no_account)
        val cloudflare = @Composable { modifier: Modifier ->
            AccountButton(R.string.create_cloudflare_account, CLOUDFLARE_SIGN_UP, modifier) {
                Logo(R.drawable.logo_cloudflare, 16)
                Text(stringResource(R.string.cloudflare), style = MaterialTheme.typography.labelMedium)
            }
        }
        if (isWithGitHub) {
            val github = @Composable { modifier: Modifier ->
                AccountButton(R.string.create_github_account, GITHUB_SIGN_UP, modifier) {
                    Logo(R.drawable.logo_github, 20)
                }
            }
            if (LocalWindowInfo.current.containerDpSize.width / LocalDensity.current.fontScale >= wide) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    cloudflare(Modifier.weight(1f))
                    github(Modifier.weight(1f))
                }
            } else {
                cloudflare(Modifier.fillMaxWidth())
                github(Modifier.fillMaxWidth())
            }
            Explanation(R.string.link_accounts)
        } else {
            cloudflare(Modifier.fillMaxWidth())
        }
    }

/** Its [height] follows the size of the texts. */
@Composable
private fun Logo(
    @DrawableRes logo: Int,
    height: Int,
) {
    val picture = painterResource(logo)
    val ratio = picture.intrinsicSize.width / picture.intrinsicSize.height
    val size = with(LocalDensity.current) { height.sp.toDp() }
    Image(picture, null, Modifier.size(size * ratio, size))
}

@Composable
private fun AccountButton(
    @StringRes description: Int,
    address: String,
    modifier: Modifier = Modifier,
    content: @Composable RowScope.() -> Unit,
) {
    val context = LocalContext.current
    val palette = LocalPalette.current
    val text = stringResource(description)
    Button(
        { openPage(context, address) },
        modifier.heightIn(min = 48.dp).semantics { contentDescription = text },
        shape = RoundedCornerShape(16.dp),
        colors = ButtonDefaults.buttonColors(palette.surface, palette.ink),
        border = BorderStroke(1.dp, palette.line),
        contentPadding = PaddingValues(8.dp),
    ) {
        Row(
            Modifier.clearAndSetSemantics {},
            Arrangement.spacedBy(6.dp),
            Alignment.CenterVertically,
        ) {
            content()
            Icon(painterResource(R.drawable.ic_page), null, Modifier.size(16.dp), palette.soft)
        }
    }
}
