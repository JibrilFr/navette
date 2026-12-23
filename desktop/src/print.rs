//! Prints the page with the recovery words.
//!
//! Windows draws the PDF, and its own printing window does the rest. Nothing is written to a file: the picture goes to
//! the program that prints through a pipe.

use crate::downloads::windows;
use std::io::{self, Write as _};
use std::os::windows::process::CommandExt as _;
use std::process::{Command, Stdio};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};

/// 300 dots per inch on the width of A4. Windows multiplies it by the scale of the screen: the page is only finer.
const WIDTH: u32 = 2_480;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Asks for a printer, then draws the picture on the whole page.
const SCRIPT: &str = "\
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
$bytes = New-Object System.IO.MemoryStream
[Console]::OpenStandardInput().CopyTo($bytes)
$picture = [System.Drawing.Image]::FromStream($bytes)
$document = New-Object System.Drawing.Printing.PrintDocument
$document.DocumentName = 'Navette'
$document.OriginAtMargins = $false
$document.add_PrintPage({
    param($from, $page)
    $area = $page.PageBounds
    $scale = [Math]::Min($area.Width / $picture.Width, $area.Height / $picture.Height)
    $left = -$page.PageSettings.HardMarginX
    $top = -$page.PageSettings.HardMarginY
    $page.Graphics.DrawImage($picture, $left, $top, [single]($picture.Width * $scale), [single]($picture.Height * $scale))
})
$owner = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true; ShowInTaskbar = $false }
$window = New-Object System.Windows.Forms.PrintDialog
$window.Document = $document
$window.UseEXDialog = $true
if ($window.ShowDialog($owner) -eq 'OK') { $document.Print() }
";

/// Shows the printing window of Windows, and returns once it is closed.
pub(crate) fn print(pdf: &[u8]) -> io::Result<()> {
    let picture = draw(pdf).map_err(io::Error::other)?;
    let program = windows().join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut child = Command::new(program)
        .args(["-NoProfile", "-NonInteractive", "-STA", "-InputFormat", "None", "-Command", SCRIPT])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Dropped at once: the program waits for the end of the picture.
    child.stdin.take().map_or(Ok(()), |mut input| input.write_all(&picture))?;
    if child.wait()?.success() { Ok(()) } else { Err(io::Error::other("the page was not printed")) }
}

/// Draws the first page of a PDF, as a PNG picture.
fn draw(pdf: &[u8]) -> windows::core::Result<Vec<u8>> {
    let file = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&file)?;
    writer.WriteBytes(pdf)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    file.Seek(0)?;
    let page = PdfDocument::LoadFromStreamAsync(&file)?.join()?.GetPage(0)?;
    let options = PdfPageRenderOptions::new()?;
    options.SetDestinationWidth(WIDTH)?;
    let picture = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&picture, &options)?.join()?;
    let length = u32::try_from(picture.Size()?).unwrap_or(u32::MAX);
    let reader = DataReader::CreateDataReader(&picture.GetInputStreamAt(0)?)?;
    reader.LoadAsync(length)?.join()?;
    let mut bytes = vec![0; usize::try_from(length).unwrap_or_default()];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use navette_client::sheet::Sheet;

    #[test]
    fn windows_can_draw_the_page() {
        let sheet =
            Sheet { title: "Navette", explanation: "Garde ces mots.", relay: "relais", words: "abeille éclair" };
        let picture = image::load_from_memory(&draw(&sheet.to_pdf()).unwrap()).unwrap().to_luma8();
        assert!(picture.width() >= WIDTH);
        // There is something on it, and it is mostly white.
        let dark = picture.pixels().filter(|pixel| pixel.0[0] < 128).count();
        assert!(dark > 1_000 && dark < picture.len() / 10, "{dark}");
    }
}
