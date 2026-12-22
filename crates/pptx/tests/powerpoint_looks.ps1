# Reads back in Microsoft PowerPoint what `write_looks_for_powerpoint` wrote.
#
#   powershell -File powerpoint_looks.ps1 <folder>
#
# As in powerpoint_check.ps1: if PowerPoint is already running this stops
# without touching it, and only the instance started here is quit.
param([Parameter(Mandatory = $true)][string]$Folder)
$ErrorActionPreference = 'Stop'
$Folder = (Resolve-Path $Folder).Path
if (Get-Process POWERPNT -ErrorAction SilentlyContinue) {
    Write-Output 'SKIP PowerPoint is already running; not using it.'
    exit 2
}
# Devanagari as code points, so that the output survives any console.
function Format-Text($t) {
    -join ($t.ToCharArray() | ForEach-Object {
            if ([int]$_ -ge 32 -and [int]$_ -lt 127) { $_ } else { '\u{0:x4}' -f [int]$_ }
        })
}
$app = New-Object -ComObject PowerPoint.Application
$failed = 0
function Test-Value($what, $got, $want) {
    if ("$got" -ceq "$want") { Write-Output "ok   $what = $got" }
    else { Write-Output "FAIL $what = $got, expected $want"; $script:failed++ }
}
try {
    $app.DisplayAlerts = 1   # ppAlertsNone
    $pres = $app.Presentations.Open((Join-Path $Folder 'looks.pptx'), -1, 0, 0)
    $s1 = $pres.Slides.Item(1); $s2 = $pres.Slides.Item(2); $s3 = $pres.Slides.Item(3)
    $note = { param($s) ($s.NotesPage.Shapes | Where-Object { $_.Type -eq 14 -and $_.PlaceholderFormat.Type -eq 2 }).TextFrame.TextRange.Text }
    Test-Value 'notes 1' (Format-Text (& $note $s1)) 'Say hello\u000d\u0928\u092e\u0938\u094d\u0924\u0947 \u092d\u0928\u094d\u0928\u0941\u0939\u094b\u0938\u094d'
    Test-Value 'notes 2' (Format-Text (& $note $s2)) '\u0926\u094b\u0938\u094d\u0930\u094b'
    Test-Value 'background 1 type' $s1.Background.Fill.Type 3          # msoFillGradient
    Test-Value 'background 1 stops' $s1.Background.Fill.GradientStops.Count 2
    Test-Value 'background 1 angle' $s1.Background.Fill.GradientAngle 90
    Test-Value 'background 1 stop 1' $s1.Background.Fill.GradientStops.Item(1).Color.RGB 255
    Test-Value 'background 1 stop 2' $s1.Background.Fill.GradientStops.Item(2).Color.ObjectThemeColor 6
    Test-Value 'background 2 type' $s2.Background.Fill.Type 6          # msoFillPicture
    Test-Value 'background 3 colour' $s3.Background.Fill.ForeColor.RGB 0x996633
    $x = $s2.Shapes.Item('Styled')
    Test-Value 'fill type' $x.Fill.Type 3
    Test-Value 'fill style' $x.Fill.GradientStyle 7                    # msoGradientFromCenter
    Test-Value 'line width' $x.Line.Weight 3
    Test-Value 'line dash' $x.Line.DashStyle 4                         # msoLineDash
    Test-Value 'line colour' $x.Line.ForeColor.ObjectThemeColor 6
    Test-Value 'shadow' $x.Shadow.Visible -1
    Test-Value 'shadow blur' $x.Shadow.Blur 4
    Test-Value 'shadow transparency' ([math]::Round($x.Shadow.Transparency, 3)) 0.6
    Test-Value 'shadow offset' ([math]::Round($x.Shadow.OffsetX, 2)) 2.12
    Test-Value 'slide link' $x.ActionSettings.Item(1).Hyperlink.SubAddress.Split(',')[1] 3
    $run = $x.TextFrame.TextRange.Runs(2)
    Test-Value 'text' (Format-Text $run.Text) 'link'
    Test-Value 'text slide link' $run.ActionSettings.Item(1).Hyperlink.SubAddress.Split(',')[1] 1
    $w = $s2.Shapes.Item('Web')
    Test-Value 'web link' $w.ActionSettings.Item(1).Hyperlink.Address 'https://example.com/a'
    Test-Value 'web tip' (Format-Text $w.ActionSettings.Item(1).Hyperlink.ScreenTip) '\u0938\u0941\u091d\u093e\u0935'
    Test-Value 'text web link' $w.TextFrame.TextRange.ActionSettings.Item(1).Hyperlink.Address 'https://example.com/b'
    $g = $s2.Shapes | Where-Object { $_.Type -eq 6 -and $_.Name -like 'Group*' }
    Test-Value 'group' "$($g.GroupItems.Count) $($g.Left) $($g.Top) $($g.Width) $($g.Height)" '2 500 100 300 50'
    foreach ($t in @(@($s1, 'push', 3855, 1.25, -1, 0, 0), @($s2, 'fade', 3849, 0.7, 0, -1, 2.5), @($s3, 'wipe', 2819, 1, -1, 0, 0))) {
        $tr = $t[0].SlideShowTransition
        # ppEffectPushUp, ppEffectFadeSmoothly, ppEffectWipeRight
        Test-Value "$($t[1]) effect" $tr.EntryEffect $t[2]
        Test-Value "$($t[1]) duration" ([math]::Round($tr.Duration, 2)) $t[3]
        Test-Value "$($t[1]) on click" $tr.AdvanceOnClick $t[4]
        Test-Value "$($t[1]) on time" $tr.AdvanceOnTime $t[5]
        Test-Value "$($t[1]) time" $tr.AdvanceTime $t[6]
    }
    # PowerPoint takes the turned group apart itself; ours must lie there too.
    $ours = @{}
    foreach ($n in 'C', 'D') {
        $o = $s2.Shapes | Where-Object { $_.Name -eq $n }
        $ours[$n] = @($o.Left, $o.Top, $o.Width, $o.Height, $o.Rotation, $o.HorizontalFlip)
    }
    foreach ($o in $s2.Shapes.Item('Whole').Ungroup()) {
        $theirs = @($o.Left, $o.Top, $o.Width, $o.Height, $o.Rotation, $o.HorizontalFlip)
        $far = 0
        for ($i = 0; $i -lt 6; $i++) { $far = [math]::Max($far, [math]::Abs($theirs[$i] - $ours[$o.Name][$i])) }
        Write-Output "     $($o.Name) theirs $theirs"
        Write-Output "     $($o.Name) ours   $($ours[$o.Name])"
        Test-Value "ungrouped $($o.Name) within 0.1" ($far -lt 0.1) 'True'
    }
    $pres.Close()
    $pres = $app.Presentations.Open((Join-Path $Folder 'rich.pptx'), -1, 0, 0)
    $s4 = $pres.Slides.Item(4)
    Test-Value 'rich notes' (Format-Text (& $note $s4)) '\u0928\u092f\u093e\u0901 \u0928\u094b\u091f'
    $left = $s4.Shapes.Item('Pair').GroupItems.Item(1)
    Test-Value 'text in group' (Format-Text $left.TextFrame.TextRange.Text) '\u0938\u092e\u0942\u0939\u092e\u093e'
    Test-Value 'rich background' $s4.Background.Fill.Type 6
    Test-Value 'animation' "$($s4.TimeLine.MainSequence.Count) $($s4.TimeLine.MainSequence.Item(1).Shape.Name)" '1 Grad'
    Test-Value 'morph time' $s4.SlideShowTransition.AdvanceTime 3
    $pres.Close()
}
finally {
    $app.Quit()
    [void][Runtime.InteropServices.Marshal]::ReleaseComObject($app)
}
Write-Output "failed: $failed"
exit $failed
