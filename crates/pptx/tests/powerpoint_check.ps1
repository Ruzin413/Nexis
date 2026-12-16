# Uses Microsoft PowerPoint through COM, without a window, to make one varied
# test file and to check that files written by ed-pptx open without a repair.
#
#   powershell -File powerpoint_check.ps1 make  <folder>   # writes powerpoint.pptx
#   powershell -File powerpoint_check.ps1 check <folder>   # opens every *.pptx there
#
# PowerPoint runs only one instance, so quitting it would close the user's
# own presentations: if PowerPoint is already running, this script stops
# without touching it. Alerts are off and personal information is removed
# from the saved file.
param(
    [Parameter(Mandatory = $true)][ValidateSet('make', 'check')][string]$Mode,
    [Parameter(Mandatory = $true)][string]$Folder
)
$ErrorActionPreference = 'Stop'
$Folder = (Resolve-Path $Folder).Path
if (Get-Process POWERPNT -ErrorAction SilentlyContinue) {
    Write-Output 'SKIP PowerPoint is already running; not using it.'
    exit 2
}
$msoFalse = 0
$msoTrue = -1
$app = New-Object -ComObject PowerPoint.Application
$failed = $false
try {
    $app.DisplayAlerts = 1   # ppAlertsNone
    if ($Mode -eq 'make') {
        $pres = $app.Presentations.Add($msoFalse)
        $pres.RemovePersonalInformation = $msoTrue
        # Title slide with notes and a transition.
        $s1 = $pres.Slides.Add(1, 1)   # ppLayoutTitle
        $s1.Shapes.Item(1).TextFrame.TextRange.Text = 'PowerPoint file शीर्षक'
        $s1.Shapes.Item(2).TextFrame.TextRange.Text = 'subtitle नेपाली'
        $s1.NotesPage.Shapes.Placeholders.Item(2).TextFrame.TextRange.Text = 'speaker notes'
        $s1.SlideShowTransition.EntryEffect = 1793   # ppEffectFade
        # Bullets at two levels, one run bold.
        $s2 = $pres.Slides.Add(2, 2)   # ppLayoutText
        $s2.Shapes.Item(1).TextFrame.TextRange.Text = 'Bullets'
        $body = $s2.Shapes.Item(2).TextFrame.TextRange
        $body.Text = "first point`rsecond क्ष`rthird"
        $body.Paragraphs(2).IndentLevel = 2
        $body.Paragraphs(3).Font.Bold = $msoTrue
        # Blank slide: a picture, an animated rectangle, an oval, a table.
        $s3 = $pres.Slides.Add(3, 12)  # ppLayoutBlank
        [string]$png = Join-Path $Folder 'dot.png'
        $bytes = [Convert]::FromBase64String('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==')
        [IO.File]::WriteAllBytes($png, $bytes)
        $s3.Shapes.AddPicture($png, $msoFalse, $msoTrue, 40, 40, 100, 100) | Out-Null
        $rect = $s3.Shapes.AddShape(1, 300, 40, 160, 80)   # msoShapeRectangle
        $rect.Name = 'Animated'
        $rect.TextFrame.TextRange.Text = 'animated'
        $s3.TimeLine.MainSequence.AddEffect($rect, 10) | Out-Null   # msoAnimEffectFade
        $oval = $s3.Shapes.AddShape(9, 500, 40, 80, 80)   # msoShapeOval
        $oval.Name = 'Still'
        $table = $s3.Shapes.AddTable(2, 2, 40, 200, 300, 80).Table
        $table.Cell(1, 1).Shape.TextFrame.TextRange.Text = 'a1'
        $table.Cell(2, 2).Shape.TextFrame.TextRange.Text = 'b2 क्ष'
        # No chart: PowerPoint refuses AddChart and AddChart2 (E_FAIL) in a
        # presentation without a window. The python-pptx file has one.
        # A last slide and two sections.
        $s4 = $pres.Slides.Add(4, 11)  # ppLayoutTitleOnly
        $s4.Shapes.Item(1).TextFrame.TextRange.Text = 'End'
        $pres.SectionProperties.AddBeforeSlide(1, 'Intro') | Out-Null
        $pres.SectionProperties.AddBeforeSlide(3, 'Details') | Out-Null
        [string]$out = Join-Path $Folder 'powerpoint.pptx'
        $pres.SaveAs($out, 24)   # ppSaveAsOpenXMLPresentation
        $pres.Close()
        Remove-Item $png
        Write-Output 'made powerpoint.pptx'
    }
    else {
        foreach ($file in Get-ChildItem -Path $Folder -Filter '*.pptx') {
            try {
                # FileName, ReadOnly, Untitled, WithWindow
                [string]$path = $file.FullName
                $pres = $app.Presentations.Open($path, $msoTrue, $msoFalse, $msoFalse)
                $count = $pres.Slides.Count
                $shapes = 0
                foreach ($s in $pres.Slides) { $shapes += $s.Shapes.Count }
                $first = ''
                if ($count -gt 0 -and $pres.Slides.Item(1).Shapes.HasTitle) {
                    $first = $pres.Slides.Item(1).Shapes.Title.TextFrame.TextRange.Text
                }
                Write-Output ("OK   {0}: {1} slides, {2} shapes, sections {3}, first title: {4}" -f $file.Name, $count, $shapes, $pres.SectionProperties.Count, $first)
                $pres.Close()
            }
            catch {
                $failed = $true
                Write-Output ("FAIL {0}: {1}" -f $file.Name, $_.Exception.Message)
            }
        }
    }
}
finally {
    $app.Quit()
    [System.Runtime.InteropServices.Marshal]::ReleaseComObject($app) | Out-Null
    [GC]::Collect()
    [GC]::WaitForPendingFinalizers()
}
if ($failed) { exit 1 }
