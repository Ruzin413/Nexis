# Uses Microsoft Word through COM, without a window, to make one varied test
# file and to check that files written by ed-docx open without a repair.
#
#   powershell -File word_check.ps1 make  <folder>   # writes word.docx
#   powershell -File word_check.ps1 shapes <folder>  # writes shapes.docx
#   powershell -File word_check.ps1 forms <folder>   # writes forms.docx
#   powershell -File word_check.ps1 check <folder>   # opens every *.docx there
#                                                    # and lists what Word finds
#
# Alerts are off. Only the Word process this script starts is quit; Word
# windows that were already open are never touched. Personal information is
# removed from the saved file.
param(
    [Parameter(Mandatory = $true)][ValidateSet('make', 'shapes', 'forms', 'check')][string]$Mode,
    [Parameter(Mandatory = $true)][string]$Folder
)
$ErrorActionPreference = 'Stop'
$Folder = (Resolve-Path $Folder).Path
$missing = [Type]::Missing

$before = @(Get-Process WINWORD -ErrorAction SilentlyContinue | ForEach-Object { $_.Id })
$word = New-Object -ComObject Word.Application
$mine = @(Get-Process WINWORD -ErrorAction SilentlyContinue | Where-Object { $before -notcontains $_.Id } | ForEach-Object { $_.Id })
$failed = $false
try {
    $word.Visible = $false
    $word.DisplayAlerts = 0
    if ($Mode -eq 'make') {
        $doc = $word.Documents.Add()
        $doc.RemovePersonalInformation = $true
        # Appends a paragraph and returns the range of its text.
        function Add([string]$text) {
            $start = $doc.Content.End - 1
            $doc.Content.InsertAfter($text)
            $r = $doc.Range($start, $start + $text.Length)
            $doc.Content.InsertParagraphAfter()
            return $r
        }
        function At([int]$pos) { return $doc.Range($pos, $pos) }
        $h = Add 'Word file शीर्षक'
        $h.Style = $doc.Styles.Item(-2)   # Heading 1
        $p = Add 'Plain bold नेपाली and more'
        $doc.Range($p.Start + 6, $p.Start + 17).Font.Bold = 1
        $l = Add 'a link'
        $doc.Hyperlinks.Add($l, 'https://example.com/') | Out-Null
        $f = Add 'Page '
        $doc.Fields.Add((At $f.End), 33) | Out-Null   # PAGE
        $n = Add 'with a note'
        $doc.Footnotes.Add((At $n.End), $missing, 'a footnote') | Out-Null
        $c = Add 'commented text'
        $doc.Comments.Add($c, 'a comment') | Out-Null
        $b1 = Add 'bullet one'
        $b2 = Add 'bullet two'
        $doc.Range($b1.Start, $b2.End).ListFormat.ApplyBulletDefault()
        $n1 = Add 'number one'
        $n2 = Add 'number two'
        $doc.Range($n1.Start, $n2.End).ListFormat.ApplyNumberDefault()
        $table = $doc.Tables.Add($doc.Paragraphs.Last.Range, 3, 2)
        $table.Borders.Enable = $true
        for ($r = 1; $r -le 3; $r++) {
            for ($col = 1; $col -le 2; $col++) {
                $table.Cell($r, $col).Range.Text = "r$r c$col क्ष"
            }
        }
        $table.Cell(3, 1).Merge($table.Cell(3, 2))
        # COM needs plain strings: a Join-Path result passed as is makes Word hang.
        [string]$png = Join-Path $Folder 'dot.png'
        $pic = Add 'picture: '
        $doc.InlineShapes.AddPicture($png, $false, $true, (At $pic.End)) | Out-Null
        $doc.TrackRevisions = $true
        Add 'tracked insertion' | Out-Null
        $doc.TrackRevisions = $false
        Add 'last paragraph' | Out-Null
        $doc.Sections.Item(1).Headers.Item(1).Range.Text = 'header text'
        [string]$out = Join-Path $Folder 'word.docx'
        $doc.SaveAs2($out, 12)
        $doc.Close([ref]0)
        Write-Output 'made word.docx'
    }
    elseif ($Mode -eq 'shapes') {
        $doc = $word.Documents.Add()
        $doc.RemovePersonalInformation = $true
        $doc.Content.InsertAfter('Text around the shapes, long enough for a line or two of it. ' * 6)
        $at = $doc.Paragraphs.Item(1).Range
        $box = $doc.Shapes.AddTextbox(1, 50, 60, 150, 60, $at)
        $box.TextFrame.TextRange.Text = "in a box बाकस`rsecond"
        $box.AlternativeText = 'a box'
        $round = $doc.Shapes.AddShape(5, 250, 60, 120, 50, $at)
        $round.TextFrame.TextRange.Text = 'round'
        $round.Rotation = 30
        $round.WrapFormat.Type = 3
        $round.ZOrder(5)
        $line = $doc.Shapes.AddLine(50, 200, 200, 150, $at)
        $line.Line.Weight = 3
        $line.Line.ForeColor.RGB = 255
        [string]$png = Join-Path $Folder 'dot.png'
        $pic = $doc.Shapes.AddPicture($png, $false, $true, 300, 150, 72, 72, $at)
        $pic.WrapFormat.Type = 1
        $pic.PictureFormat.CropLeft = 18
        $pic.RelativeHorizontalPosition = 0
        $pic.Left = -999995
        [string]$out = Join-Path $Folder 'shapes.docx'
        $doc.SaveAs2($out, 12)
        $doc.Close([ref]0)
        Write-Output 'made shapes.docx'
    }
    elseif ($Mode -eq 'forms') {
        $doc = $word.Documents.Add()
        # A text per paragraph; the control replaces or follows it.
        foreach ($t in 'Name: ', 'Agreed: ', 'Colour: ', 'Size: ', 'Day: ', 'alone', 'done') { $doc.Content.InsertAfter($t); $doc.Content.InsertParagraphAfter() }
        function End([int]$n) { $r = $doc.Paragraphs.Item($n).Range; return $doc.Range($r.End - 1, $r.End - 1) }
        $c = $doc.ContentControls.Add(1, (End 1)); $c.Title = 'Full name'; $c.Tag = 'name'
        $c = $doc.ContentControls.Add(8, (End 2)); $c.Checked = $true
        $c = $doc.ContentControls.Add(4, (End 3)); $c.DropdownListEntries.Add('Red', 'r') | Out-Null; $c.DropdownListEntries.Add('Green', 'g') | Out-Null; $c.DropdownListEntries.Item(2).Select()
        $c = $doc.ContentControls.Add(3, (End 4)); $c.DropdownListEntries.Add('Small', 's') | Out-Null; $c.Range.Text = 'huge'; $c.LockContentControl = $true
        $c = $doc.ContentControls.Add(6, (End 5)); $c.DateDisplayFormat = 'd MMMM yyyy'; $c.Range.Text = '5 March 2024'
        $last = $doc.ContentControls.Add(1, $doc.Paragraphs.Item(6).Range)
        $s = $doc.Sections.Item(1)
        for ($i = -4; $i -le -1; $i++) { $b = $s.Borders.Item($i); $b.LineStyle = 7; $b.LineWidth = 6; $b.Color = 255 }
        $s.Borders.DistanceFrom = 1
        $doc.Background.Fill.ForeColor.RGB = 0xCCFFFF
        $doc.Background.Fill.Visible = -1
        $doc.Background.Fill.Solid()
        $h = $s.Headers.Item(1)
        $m = $h.Shapes.AddTextEffect(0, 'DRAFT', 'Calibri', 1, 0, 0, 0, 0)
        $m.Name = 'PowerPlusWaterMarkObject1'
        $m.TextEffect.NormalizedHeight = 0
        $m.Line.Visible = 0
        $m.Fill.Visible = -1
        $m.Fill.Solid()
        $m.Fill.ForeColor.RGB = 0xC0C0C0
        $m.Fill.Transparency = 0.5
        $m.Rotation = 315
        $m.LockAspectRatio = -1
        $m.Height = 165
        $m.Width = 412
        $m.WrapFormat.Type = 3
        $m.RelativeHorizontalPosition = 0
        $m.RelativeVerticalPosition = 0
        $m.Left = -999995
        $m.Top = -999995
        $props = $doc.BuiltInDocumentProperties
        foreach ($p in @(('Title', 'Form'), ('Subject', 'A subject'), ('Author', 'A. Writer'), ('Keywords', 'one, two'), ('Comments', 'said & done'), ('Category', 'Forms'), ('Company', 'Nexis'), ('Manager', 'The boss'))) {
            $item = [System.__ComObject].InvokeMember('Item', 'GetProperty', $null, $props, @($p[0]))
            [System.__ComObject].InvokeMember('Value', 'SetProperty', $null, $item, @($p[1])) | Out-Null
        }
        # Last: Word does no more to a document while the selection is locked.
        $last.LockContents = $true
        [string]$out = Join-Path $Folder 'forms.docx'
        $doc.SaveAs2($out, 12)
        $doc.Close([ref]0)
        Write-Output 'made forms.docx'
    }
    else {
        foreach ($file in Get-ChildItem -Path $Folder -Filter '*.docx') {
            try {
                # FileName, ConfirmConversions, ReadOnly, AddToRecentFiles; the
                # rest keep their defaults, which do not repair.
                [string]$path = $file.FullName
                $doc = $word.Documents.Open($path, $false, $true, $false)
                $count = $doc.Paragraphs.Count
                $first = $doc.Paragraphs.Item(1).Range.Text.Trim()
                Write-Output ("OK   {0}: {1} paragraphs, first: {2}" -f $file.Name, $count, $first)
                for ($i = 1; $i -le $doc.ContentControls.Count; $i++) {
                    $x = $doc.ContentControls.Item($i)
                    $more = if ($x.Type -eq 8) { ' checked=' + $x.Checked } elseif ($x.Type -eq 6) { ' format=' + $x.DateDisplayFormat } elseif ($x.Type -in 3, 4) { ' items=' + $x.DropdownListEntries.Count } else { '' }
                    Write-Output ("     control type={0} title=[{1}] tag=[{2}] prompt={3} locked={4}/{5}{6} [{7}]" -f $x.Type, $x.Title, $x.Tag, $x.ShowingPlaceholderText, $x.LockContents, $x.LockContentControl, $more, $x.Range.Text)
                    # Word lists nothing else while the selection is in a locked one.
                    $x.LockContents = $false
                }
                foreach ($x in $doc.Sections) {
                    $ps = $x.PageSetup
                    $cols = @($ps.TextColumns | ForEach-Object { '{0:0.#}+{1:0.#}' -f $_.Width, $_.SpaceAfter }) -join ' '
                    $pn = $x.Footers.Item(1).PageNumbers
                    Write-Output ("     section start={0} paper={1:0.#}x{2:0.#} columns={3} [{4}] line={5} number={6}/{7} header=[{8}]" -f $ps.SectionStart, $ps.PageWidth, $ps.PageHeight, $ps.TextColumns.Count, $cols, $ps.TextColumns.LineBetween, $pn.RestartNumberingAtSection, $pn.StartingNumber, $x.Headers.Item(1).Range.Text.Trim())
                }
                for ($i = 1; $i -le $doc.Tables.Count; $i++) {
                    $t = $doc.Tables.Item($i)
                    $cells = @($t.Range.Cells | ForEach-Object { '{0},{1}={2}' -f $_.RowIndex, $_.ColumnIndex, $_.Range.Text }) -join ' '
                    Write-Output ("     table {0}x{1}: {2}" -f $t.Rows.Count, $t.Columns.Count, $cells)
                }
                # In lists.docx the text of a paragraph is the label it must have.
                if ($file.Name -like 'lists*') {
                    $good = 0
                    foreach ($x in $doc.ListParagraphs) {
                        $label = $x.Range.ListFormat.ListString
                        $said = $x.Range.Text.TrimEnd("`r")
                        if ($label -ceq $said) { $good++ } else { Write-Output ("     label [{0}] is not [{1}]" -f $label, $said) }
                    }
                    Write-Output ("     {0} labels as expected" -f $good)
                }
                for ($i = 1; $i -le $doc.InlineShapes.Count; $i++) {
                    $x = $doc.InlineShapes.Item($i)
                    Write-Output ("     inline type={0} {1:0.#}x{2:0.#} alt=[{3}]" -f $x.Type, $x.Width, $x.Height, $x.AlternativeText)
                }
                $all = @($doc.Shapes) + @($doc.Sections.Item(1).Headers.Item(1).Shapes)
                foreach ($x in $all) {
                    $said = if ($x.Type -ne 13 -and $x.Type -ne 3 -and $x.TextFrame.HasText) { $x.TextFrame.TextRange.Text } else { '' }
                    Write-Output ("     shape type={0} form={1} {2:0.#}x{3:0.#} at {4:0.#}/{5} {6:0.#}/{7} wrap={8} turn={9} fill={10}/{11:X6} line={12}/{13:0.##} alt=[{14}] text=[{15}]" -f $x.Type, $x.AutoShapeType, $x.Width, $x.Height, $x.Left, $x.RelativeHorizontalPosition, $x.Top, $x.RelativeVerticalPosition, $x.WrapFormat.Type, $x.Rotation, $x.Fill.Visible, $x.Fill.ForeColor.RGB, $x.Line.Visible, $x.Line.Weight, $x.AlternativeText, $said)
                    if ($x.Type -eq 13) { Write-Output ("       crop left={0:0.#} top={1:0.#} right={2:0.#}" -f $x.PictureFormat.CropLeft, $x.PictureFormat.CropTop, $x.PictureFormat.CropRight) }
                }
                foreach ($p in 'Title', 'Subject', 'Author', 'Keywords', 'Comments', 'Category', 'Company', 'Manager', 'Last Author') {
                    $item = [System.__ComObject].InvokeMember('Item', 'GetProperty', $null, $doc.BuiltInDocumentProperties, @($p))
                    $v = [System.__ComObject].InvokeMember('Value', 'GetProperty', $null, $item, $null)
                    if ($v) { Write-Output ("     property {0}: [{1}]" -f $p, $v) }
                }
                foreach ($x in $doc.Sections) {
                    $b = $x.Borders
                    if ($b.Enable) { Write-Output ("     page border line={0} width={1} colour={2:X6} space={3} from={4} first={5} others={6}" -f $b.Item(-1).LineStyle, $b.Item(-1).LineWidth, $b.Item(-1).Color, $b.DistanceFromTop, $b.DistanceFrom, $b.EnableFirstPageInSection, $b.EnableOtherPagesInSection) }
                }
                if ($doc.Background.Fill.Visible) { Write-Output ("     background {0:X6}" -f $doc.Background.Fill.ForeColor.RGB) }
                if ($file.Name -like 'styles*') {
                    foreach ($x in $doc.Styles) {
                        if ($x.BuiltIn -and $x.NameLocal -notin 'Normal', 'Heading 1', 'Title') { continue }
                        $next = if ($x.Type -eq 1) { $x.NextParagraphStyle.NameLocal } else { '' }
                        Write-Output ("     style {0} on [{1}] next [{2}] {3} {4} bold={5} {6:X6} gallery={7}" -f $x.NameLocal, $x.BaseStyle.NameLocal, $next, $x.Font.Name, $x.Font.Size, $x.Font.Bold, $x.Font.Color, $x.QuickStyle)
                    }
                    $colours = @(1..12 | ForEach-Object { '{0:X6}' -f $doc.DocumentTheme.ThemeColorScheme.Colors($_).RGB }) -join ' '
                    $fonts = $doc.DocumentTheme.ThemeFontScheme
                    Write-Output ("     theme {0} fonts {1} / {2}" -f $colours, $fonts.MajorFont.Item(1).Name, $fonts.MinorFont.Item(1).Name)
                }
                $doc.Bookmarks.ShowHidden = $true
                for ($i = 1; $i -le $doc.Bookmarks.Count; $i++) { $b = $doc.Bookmarks.Item($i); Write-Output ("     bookmark {0}: [{1}]" -f $b.Name, $b.Range.Text) }
                # What Word works out itself must be what the file says.
                $old = @(for ($i = 1; $i -le $doc.Fields.Count; $i++) { $doc.Fields.Item($i).Result.Text })
                if ($old.Count -gt 0) {
                    $doc.Repaginate()
                    $doc.Fields.Update() | Out-Null
                    for ($i = 1; $i -le $doc.Fields.Count; $i++) {
                        $f = $doc.Fields.Item($i)
                        $same = if ($f.Result.Text -ceq $old[$i - 1]) { 'same' } else { 'WAS [' + $old[$i - 1] + '] NOW' }
                        Write-Output ("     field {0} {1} [{2}]" -f $f.Code.Text.Trim(), $same, $f.Result.Text)
                    }
                }
                foreach ($c in $doc.Comments) {
                    $to = if ($c.Ancestor) { ' reply to ' + $c.Ancestor.Range.Text } else { '' }
                    Write-Output ("     comment [{0}] {1} ({2}) on [{3}] done={4}{5}" -f $c.Range.Text, $c.Author, $c.Initial, $c.Scope.Text, $c.Done, $to)
                }
                foreach ($r in $doc.Revisions) {
                    Write-Output ("     revision type {0} by {1} at {2:s}: [{3}]" -f $r.Type, $r.Author, $r.Date, $r.Range.Text)
                }
                # By number: listing them with foreach does not always end.
                for ($i = 1; $i -le $doc.Footnotes.Count; $i++) { $n = $doc.Footnotes.Item($i); Write-Output ("     footnote {0}: [{1}]" -f $n.Index, $n.Range.Text) }
                for ($i = 1; $i -le $doc.Endnotes.Count; $i++) { $n = $doc.Endnotes.Item($i); Write-Output ("     endnote {0}: [{1}]" -f $n.Index, $n.Range.Text) }
                $doc.Close([ref]0)
            }
            catch {
                $failed = $true
                Write-Output ("FAIL {0}: {1}" -f $file.Name, $_.Exception.Message)
            }
        }
    }
}
finally {
    $word.Quit([ref]0)
    [System.Runtime.InteropServices.Marshal]::ReleaseComObject($word) | Out-Null
    [GC]::Collect()
    [GC]::WaitForPendingFinalizers()
    Start-Sleep -Seconds 2
    foreach ($id in $mine) {
        Stop-Process -Id $id -Force -ErrorAction SilentlyContinue
    }
}
if ($failed) { exit 1 }
