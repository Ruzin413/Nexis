# Reads back in Microsoft PowerPoint what `write_parts_for_powerpoint` wrote,
# and saves a picture of each slide as PowerPoint draws it.
#
#   powershell -File powerpoint_parts.ps1 <folder>
#
# If PowerPoint is already running this stops without touching it, and only
# the instance started here is quit.
param([Parameter(Mandatory = $true)][string]$Folder)
$ErrorActionPreference = 'Stop'
$Folder = (Resolve-Path $Folder).Path
if (Get-Process POWERPNT -ErrorAction SilentlyContinue) {
    Write-Output 'SKIP PowerPoint is already running; not using it.'
    exit 2
}
function Format-Text($t) {
    -join ($t.ToCharArray() | ForEach-Object {
            if ([int]$_ -ge 32 -and [int]$_ -lt 127) { $_ } else { '\u{0:x4}' -f [int]$_ }
        })
}
$failed = 0
function Test-Value($what, $got, $want) {
    if ("$got" -ceq "$want") { Write-Output "ok   $what = $got" }
    else { Write-Output "FAIL $what = $got, expected $want"; $script:failed++ }
}
$app = New-Object -ComObject PowerPoint.Application
try {
    $app.DisplayAlerts = 1   # ppAlertsNone
    $pres = $app.Presentations.Open((Join-Path $Folder 'parts.pptx'), -1, 0, 0)
    Test-Value 'slides' $pres.Slides.Count 6
    Test-Value 'chart' @($pres.Slides.Item(4).Shapes | Where-Object { $_.HasChart -eq -1 }).Count 1
    $s = $pres.Slides.Item(5)
    $m = $s.TimeLine.MainSequence
    Test-Value 'effects' $m.Count 3
    # Type, trigger (1 click, 3 after previous), exit, seconds.
    $e = $m.Item(1); Test-Value 'fade' "$($e.EffectType) $($e.Timing.TriggerType) $($e.Exit) $([math]::Round($e.Timing.Duration, 2))" '10 1 0 0.5'
    $e = $m.Item(2); Test-Value 'fly in' "$($e.EffectType) $($e.Timing.TriggerType) $($e.Exit) $([math]::Round($e.Timing.Duration, 2))" '2 3 0 0.75'
    Test-Value 'from the left' $e.EffectParameters.Direction 4
    $e = $m.Item(3); Test-Value 'disappear' "$($e.EffectType) $($e.Timing.TriggerType) $($e.Exit)" '1 1 -1'
    Test-Value 'gradient' "$($s.Shapes.Item(2).Fill.Type) $($s.Shapes.Item(2).Fill.GradientStyle)" '3 7'
    $t = $s.SlideShowTransition
    Test-Value 'push' "$($t.AdvanceOnTime) $($t.AdvanceTime)" '-1 2'
    $s = $pres.Slides.Item(6)
    $table = ($s.Shapes | Where-Object { $_.HasTable -eq -1 }).Table
    Test-Value 'table' "$($table.Rows.Count) $($table.Columns.Count)" '3 4'
    Test-Value 'cell' (Format-Text $table.Cell(2, 2).Shape.TextFrame.TextRange.Text) '\u0926\u0941\u0908'
    $p = $s.Shapes | Where-Object { $_.Type -eq 13 }
    Test-Value 'crop' "$($p.PictureFormat.CropLeft -gt 0) $($p.PictureFormat.CropRight) $($p.Width) $($p.Height)" 'True 0 150 150'
    Write-Output "link: $(Format-Text $p.ActionSettings.Item(1).Hyperlink.Address)"
    foreach ($s in $pres.Slides) { $s.Export((Join-Path $Folder "ppt$($s.SlideIndex).png"), 'PNG', 960, 720) }
    $pres.Close()
    $pres = $app.Presentations.Open((Join-Path $Folder 'big.pptx'), -1, 0, 0)
    Test-Value 'big' $pres.Slides.Count 200
    $pres.Close()
}
finally {
    $app.Quit()
    [void][Runtime.InteropServices.Marshal]::ReleaseComObject($app)
}
Write-Output "failed: $failed"
exit $failed
