package io.github.jibrilfr.navette.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextFieldColors
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentDataType
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDataType
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

/** Where the person types something. The [label] is short: it moves to the border. The rest goes in [help], below. */
@Composable
fun Field(
    value: String,
    onChange: (String) -> Unit,
    @StringRes label: Int,
    modifier: Modifier = Modifier,
    keyboard: KeyboardOptions = KeyboardOptions.Default,
    minLines: Int = 1,
    @StringRes help: Int? = null,
    @StringRes example: Int? = null,
) {
    OutlinedTextField(
        value,
        onChange,
        modifier.fillMaxWidth(),
        label = { Text(stringResource(label)) },
        placeholder = example?.let { { Text(stringResource(it)) } },
        supportingText = help?.let { { Text(stringResource(it)) } },
        singleLine = minLines == 1,
        minLines = minLines,
        keyboardOptions = keyboard,
        shape = RoundedCornerShape(18.dp),
        colors = colors(),
    )
}

/** The same, for something that nobody may read, and that nothing may offer to keep. */
@Composable
fun SecretField(
    state: TextFieldState,
    @StringRes label: Int,
    modifier: Modifier = Modifier,
    isEnabled: Boolean = true,
) = OutlinedSecureTextField(
    state,
    modifier.fillMaxWidth().semantics { contentDataType = ContentDataType.None },
    enabled = isEnabled,
    label = { Text(stringResource(label)) },
    shape = RoundedCornerShape(18.dp),
    colors = colors(),
)

@Composable
private fun colors(): TextFieldColors {
    val palette = LocalPalette.current
    return OutlinedTextFieldDefaults.colors(
        focusedBorderColor = palette.accent,
        focusedLabelColor = palette.accent,
        cursorColor = palette.accent,
    )
}
