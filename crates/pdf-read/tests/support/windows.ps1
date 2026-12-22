# Draws the pages of PDF files with Windows.Data.Pdf, as name-page.bmp.
param([string]$folder, [double]$scale = 1, [int]$most = 6)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
[void][Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime]
[void][Windows.Data.Pdf.PdfDocument, Windows.Data.Pdf, ContentType = WindowsRuntime]
[void][Windows.Storage.Streams.InMemoryRandomAccessStream, Windows.Storage.Streams, ContentType = WindowsRuntime]
$methods = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 }
$typed = $methods | Where-Object { $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }
$plain = $methods | Where-Object { $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncAction' }
function Wait-Result($operation, $type) { $t = $typed.MakeGenericMethod($type).Invoke($null, @($operation)); $t.Wait(); $t.Result }
foreach ($path in Get-ChildItem $folder -Filter *.pdf) {
    if (Test-Path (Join-Path $folder ($path.BaseName + '-1.bmp'))) { continue }
    try {
        $file = Wait-Result ([Windows.Storage.StorageFile]::GetFileFromPathAsync($path.FullName)) ([Windows.Storage.StorageFile])
        $pdf = Wait-Result ([Windows.Data.Pdf.PdfDocument]::LoadFromFileAsync($file)) ([Windows.Data.Pdf.PdfDocument])
    } catch { "cannot open $($path.Name): $($_.Exception.InnerException.Message)"; continue }
    for ($i = 0; $i -lt [Math]::Min($pdf.PageCount, $most); $i++) {
        $page = $pdf.GetPage($i)
        $options = New-Object Windows.Data.Pdf.PdfPageRenderOptions
        # Windows measures pages in units of 1/96 inch.
        $options.DestinationWidth = [Math]::Max(1, [Math]::Round($page.Size.Width * 0.75 * $scale))
        $options.DestinationHeight = [Math]::Max(1, [Math]::Round($page.Size.Height * 0.75 * $scale))
        $options.BitmapEncoderId = [Guid]'69BE8BB4-D66D-47C8-865A-ED1589433782'
        $stream = New-Object Windows.Storage.Streams.InMemoryRandomAccessStream
        $plain.Invoke($null, @($page.RenderToStreamAsync($stream, $options))).Wait()
        $reader = [System.IO.WindowsRuntimeStreamExtensions]::AsStreamForRead($stream)
        $out = [System.IO.File]::Create((Join-Path $folder "$($path.BaseName)-$($i + 1).bmp"))
        $reader.CopyTo($out); $out.Close(); $page.Dispose()
    }
    "$($path.Name): $($pdf.PageCount) pages"
}
