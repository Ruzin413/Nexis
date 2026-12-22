# Uses Microsoft Word through COM, without a window, to make one varied test
# file and to check that files written by ed-docx open without a repair.
#
#   powershell -File word_check.ps1 make  <folder>   # writes word.docx
#   powershell -File word_check.ps1 check <folder>   # opens every *.docx there
#                                                    # and lists what Word finds
#
# Alerts are off. Only the Word process this script starts is quit; Word
# windows that were already open are never touched. Personal information is
# removed from the saved file.
param(
    [Parameter(Mandatory = $true)][ValidateSet('make', 'check')][string]$Mode,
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
