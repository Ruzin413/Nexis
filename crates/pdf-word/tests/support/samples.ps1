# Writes documents with Word, each as .docx and as PDF. Word must not be open.
param([string]$folder)
$ErrorActionPreference = 'Stop'
if (Get-Process WINWORD -ErrorAction SilentlyContinue) { throw 'Word is open' }
$null = New-Item -ItemType Directory -Force $folder
$word = New-Object -ComObject Word.Application
$word.Visible = $false
$word.DisplayAlerts = 0
$word.Options.AutoFormatAsYouTypeApplyBulletedLists = $false
$word.Options.CheckSpellingAsYouType = $false
$word.Options.CheckGrammarAsYouType = $false

$lorem = @(
 'The committee met on Tuesday to discuss the annual budget, and everyone agreed that the well-known figures from last year needed a careful second look before anything was printed.',
 'Several members asked for a longer explanation. The treasurer answered that the cost of transport had risen by twelve percent, while the income from membership fees had stayed almost the same.',
 'It was decided to publish a short report every three months. Each report describes what was planned, what was done and what it cost, so that readers can follow the work without attending the meetings.',
 'Volunteers will check the numbers independently. If they find a mistake, they write to the office, which corrects the report and sends the new version to all members within two weeks.')
$nepali = @(
 'सबै व्यक्तिहरू जन्मजात स्वतन्त्र हुन् र तिनीहरूको समान अधिकार र महत्त्व छ। निजहरूमा विचार शक्ति र सद्विचार भएकोले निजहरूले आपसमा भातृत्वको भावनाबाट व्यवहार गर्नु पर्छ।',
 'प्रत्येक व्यक्तिलाई जीवन, स्वतन्त्रता र सुरक्षाको अधिकार छ। कृपया कार्यालयमा सम्पर्क गर्नुहोस् ताकि दुर्घटनाको सूचना समयमै पाइयोस्।',
 'पृथ्वी घुम्छ, सूर्य उदाउँछ, वृक्षहरू बढ्छन् र ऋतुहरू फेरिन्छन् भन्ने कुरा सत्य हो। राष्ट्रपति र प्रधानमन्त्रीले संयुक्त रूपमा कार्यक्रमको शुभारम्भ गर्नुभयो।')

function New-Doc { $script:d = $word.Documents.Add(); $script:s = $word.Selection }
function Add-Text([string]$text, [string]$style = 'Normal') {
  $s.Style = $d.Styles.Item($style); $s.ParagraphFormat.Reset(); $s.Font.Reset(); $s.TypeText($text)
}
function End-Par { $s.TypeParagraph() }
function Add-Par([string]$text, [string]$style = 'Normal') { Add-Text $text $style; End-Par }
function Save-Doc([string]$name) {
  $d.SaveAs2("$folder\$name.docx", 16)
  # Without tags, as many programs write PDF files, and with tags.
  $d.ExportAsFixedFormat("$folder\$name.pdf", 17, $false, 0, 0, 1, 1, 0, $false, $true, 0, $false, $true, $false)
  $d.ExportAsFixedFormat("$folder\$name-tagged.pdf", 17, $false, 0, 0, 1, 1, 0, $true, $true, 1, $true, $true, $false)
  $d.Close(0)
}
$jpg = "$folder\picture.png"
Add-Type -AssemblyName System.Drawing
$b = New-Object System.Drawing.Bitmap 160, 100
for ($x = 0; $x -lt 160; $x++) { for ($y = 0; $y -lt 100; $y++) { $b.SetPixel($x, $y, [System.Drawing.Color]::FromArgb($x, 2 * $y, 120)) } }
$b.Save($jpg); $b.Dispose()

try {
  # 1. Formats of text and paragraphs.
  New-Doc
  Add-Par 'Annual report of the committee' 'Title'
  Add-Par 'Introduction' 'Heading 1'
  Add-Par $lorem[0]
  Add-Text ''; $s.ParagraphFormat.Alignment = 3; $s.TypeText($lorem[1] + ' ' + $lorem[2]); End-Par
  Add-Par 'What was decided' 'Heading 2'
  Add-Text 'Some words are '
  $s.Font.Bold = 1; $s.TypeText('bold'); $s.Font.Bold = 0; $s.TypeText(', some are ')
  $s.Font.Italic = 1; $s.TypeText('italic words'); $s.Font.Italic = 0; $s.TypeText(', others ')
  $s.Font.Underline = 1; $s.TypeText('underlined here'); $s.Font.Underline = 0; $s.TypeText(' or ')
  $s.Font.Color = 255; $s.TypeText('red'); $s.Font.Color = -16777216; $s.TypeText(' or ')
  $s.Font.StrikeThrough = 1; $s.TypeText('struck out'); $s.Font.StrikeThrough = 0; $s.TypeText(' or ')
  $mark = $s.Start; $s.TypeText('marked yellow'); $s.TypeText(', and water is H')
  $s.Font.Subscript = 1; $s.TypeText('2'); $s.Font.Subscript = 0; $s.TypeText('O while area is m')
  $s.Font.Superscript = 1; $s.TypeText('2'); $s.Font.Superscript = 0; $s.TypeText('.')
  End-Par
  $d.Range($mark, $mark + 13).HighlightColorIndex = 7
  Add-Text ''; $s.ParagraphFormat.Alignment = 1; $s.TypeText('This line is in the middle'); End-Par
  Add-Text ''; $s.ParagraphFormat.Alignment = 2; $s.TypeText('This line is on the right'); End-Par
  Add-Text ''; $s.ParagraphFormat.LeftIndent = 36; $s.ParagraphFormat.RightIndent = 36; $s.TypeText($lorem[3]); End-Par
  Add-Text ''; $s.ParagraphFormat.FirstLineIndent = 28; $s.ParagraphFormat.SpaceAfter = 0; $s.TypeText($lorem[2]); End-Par
  Add-Text ''; $s.ParagraphFormat.FirstLineIndent = 28; $s.ParagraphFormat.SpaceAfter = 0; $s.TypeText($lorem[0]); End-Par
  Add-Text ''; $s.ParagraphFormat.LineSpacingRule = 2; $s.Font.Name = 'Times New Roman'; $s.Font.Size = 13; $s.TypeText($lorem[1]); End-Par
  Add-Par 'A third level' 'Heading 3'
  Add-Text 'More is on '
  $null = $d.Hyperlinks.Add($s.Range, 'https://example.org/report', '', '', 'the web page'); $null = $s.EndKey(6)
  $s.TypeText(' of the committee.'); End-Par
  $s.Font.Name = 'Consolas'; $s.TypeText('let total = 12;')
  Save-Doc 'formats'

  # 2. Lists.
  New-Doc
  Add-Par 'Shopping' 'Heading 1'
  Add-Par 'Things to buy before the trip:'
  foreach ($t in 'Bread and butter', $lorem[3], 'Tea') { Add-Par $t 'List Bullet' }
  Add-Par 'inside another one' 'List Bullet 2'
  Add-Par 'Sugar' 'List Bullet'
  Add-Par 'Steps in their order:'
  foreach ($t in 'Open the door', $lorem[1], 'Close the door') { Add-Par $t 'List Number' }
  Add-Par 'Then some text that belongs to no list at all.'
  $from = $s.Start
  $s.Style = $d.Styles.Item('Normal')
  $s.TypeText('First part'); End-Par; $s.TypeText('Detail of it'); End-Par; $s.TypeText('More detail'); End-Par; $s.TypeText('Second part'); End-Par
  $r = $d.Range($from, $s.Start - 1)
  $r.ListFormat.ApplyListTemplate($word.ListGalleries.Item(3).ListTemplates.Item(1), $false, 0)
  $d.Range($r.Paragraphs.Item(2).Range.Start, $r.Paragraphs.Item(3).Range.End - 1).ListFormat.ListIndent()
  $null = $s.EndKey(6); $s.Style = $d.Styles.Item('Normal'); $s.Range.ListFormat.RemoveNumbers()
  $s.TypeText('The end of the lists.')
  Save-Doc 'lists'

  # 3. Tables and a picture, with a header and page numbers.
  New-Doc
  $sec = $d.Sections.Item(1)
  $sec.Headers.Item(1).Range.Text = 'Accounts of the office'
  $f = $sec.Footers.Item(1).Range
  $f.Text = 'Page '
  $f.Collapse(0); $null = $d.Fields.Add($f, 33)
  $sec.Footers.Item(1).Range.ParagraphFormat.Alignment = 1
  Add-Par 'Income and costs' 'Heading 1'
  Add-Par $lorem[0]
  function Fill($t, $rows) { for ($i = 0; $i -lt $rows.Count; $i++) { for ($j = 0; $j -lt $rows[$i].Count; $j++) { if ($rows[$i][$j] -ne $null) { $t.Cell($i + 1, $j + 1).Range.Text = $rows[$i][$j] } } } }
  $rows = @(@('Month', 'Income', 'Costs', 'Remark'), @('January', '1,200.50', '900.00', 'Quiet'), @('February', '1,350.00', '1,410.25', 'A new printer and paper for the whole year were bought'), @('March', '980.75', '640.00', ''), @('Total', '3,531.25', '2,950.25', 'Good'))
  $t = $d.Tables.Add($s.Range, 5, 4); $t.Style = 'Table Grid'; Fill $t $rows
  $t.Rows.Item(1).Range.Font.Bold = 1
  for ($i = 2; $i -le 5; $i++) { $t.Cell($i, 2).Range.ParagraphFormat.Alignment = 2; $t.Cell($i, 3).Range.ParagraphFormat.Alignment = 2 }
  $null = $s.EndKey(6)
  Add-Par 'Between the tables there is a line of text.'
  $rows = @(@('Name', 'City', 'Age'), @('Sita', 'Kathmandu', '31'), @('Ram', 'Pokhara', '45'), @('Gita', 'Lalitpur', '28'))
  $t = $d.Tables.Add($s.Range, 4, 3); $t.Borders.Enable = 0; Fill $t $rows
  $null = $s.EndKey(6)
  Add-Par 'A table with joined cells comes next.'
  $t = $d.Tables.Add($s.Range, 4, 3); $t.Style = 'Table Grid'
  $rows = @(@('Both years', $null, $null), @('Office', '2024', '2025'), @('North', '12', '14'), @('South', '9', '11')); Fill $t $rows
  $t.Cell(1, 1).Merge($t.Cell(1, 3))
  $t.Rows.Item(1).Shading.BackgroundPatternColor = 14277081
  $null = $s.EndKey(6)
  Add-Text 'Below is a picture.'; End-Par
  $null = $s.InlineShapes.AddPicture($jpg, $false, $true); End-Par
  for ($i = 0; $i -lt 9; $i++) { Add-Par ($lorem[$i % 4] + ' ' + $lorem[($i + 1) % 4]) }
  $t = $d.Tables.Add($s.Range, 30, 3); $t.Style = 'Table Grid'
  for ($i = 1; $i -le 30; $i++) { $t.Cell($i, 1).Range.Text = "Row $i"; $t.Cell($i, 2).Range.Text = "$($i * 37)"; $t.Cell($i, 3).Range.Text = "Remark number $i" }
  $null = $s.EndKey(6)
  Add-Text 'The end.'
  Save-Doc 'tables'

  # 4. Two columns below a title over the whole width.
  New-Doc
  Add-Par 'The newsletter' 'Title'
  Add-Par $lorem[0]
  $s.InsertBreak(3)
  $d.Sections.Item(2).PageSetup.TextColumns.SetCount(2)
  Add-Par 'First story' 'Heading 1'
  for ($i = 0; $i -lt 7; $i++) { Add-Text ''; $s.ParagraphFormat.Alignment = 3; $s.TypeText($lorem[$i % 4]); End-Par }
  Add-Par 'Second story' 'Heading 1'
  for ($i = 0; $i -lt 8; $i++) { Add-Par $lorem[($i + 1) % 4] }
  Add-Text $lorem[2]
  Save-Doc 'columns'

  # 5. Devanagari.
  New-Doc
  $s.Font.Name = 'Nirmala UI'
  $d.Styles.Item('Normal').Font.NameBi = 'Nirmala UI'; $d.Styles.Item('Normal').Font.Name = 'Nirmala UI'
  Add-Par 'वार्षिक प्रतिवेदन' 'Heading 1'
  Add-Par $nepali[0]
  Add-Text ''; $s.ParagraphFormat.Alignment = 3; $s.TypeText($nepali[1] + ' ' + $nepali[2]); End-Par
  Add-Par 'कार्यक्रमहरू' 'Heading 2'
  foreach ($t in 'किताब र कापी', 'विद्यार्थीको परीक्षा', 'शिक्षक तालिम') { Add-Par $t 'List Bullet' }
  Add-Par 'यो Microsoft Word 2016 बाट बनेको फाइल हो, English शब्दहरू पनि छन्।'
  Add-Text ''; $s.Font.Bold = 1; $s.Font.BoldBi = 1; $s.TypeText('यो वाक्य बाक्लो छ।'); $s.Font.Bold = 0; $s.Font.BoldBi = 0; End-Par
  $rows = @(@('नाम', 'सहर', 'उमेर'), @('सीता', 'काठमाडौँ', '३१'), @('राम', 'पोखरा', '४५'))
  $t = $d.Tables.Add($s.Range, 3, 3); $t.Style = 'Table Grid'; Fill $t $rows
  $null = $s.EndKey(6)
  Add-Text $nepali[2]
  Save-Doc 'nepali'

  # 6. A letter: another font, tabs, an address, page breaks.
  New-Doc
  $n = $d.Styles.Item('Normal'); $n.Font.Name = 'Arial'; $n.Font.Size = 11; $n.ParagraphFormat.SpaceAfter = 6; $n.ParagraphFormat.LineSpacingRule = 0
  $s.Font.Reset(); $s.ParagraphFormat.Reset()
  foreach ($t in 'Green Valley School', 'Post box 12', 'Pokhara 33700') { Add-Text ''; $s.ParagraphFormat.SpaceAfter = 0; $s.TypeText($t); End-Par }
  Add-Text ''; $s.ParagraphFormat.Alignment = 2; $s.TypeText('12 March 2025'); End-Par
  Add-Text 'Dear parents,'; End-Par
  Add-Par $lorem[0]
  Add-Par ($lorem[1] + ' ' + $lorem[3])
  foreach ($t in "Start`t10:00`tMain hall", "Lunch`t12:30`tGarden", "End`t16:00`tMain gate") {
    Add-Text ''; $null = $s.ParagraphFormat.TabStops.Add(90); $null = $s.ParagraphFormat.TabStops.Add(200); $s.TypeText($t); End-Par }
  Add-Par $lorem[2]
  Add-Text 'Yours sincerely,'; End-Par
  $s.InsertBreak(7)
  $s.Font.Bold = 1; $s.TypeText('Conditions of the trip'); $s.Font.Bold = 0; End-Par
  foreach ($t in 'Children need the consent of a parent.', $lorem[3], 'Lunch is paid by the school.') { Add-Par $t 'List Number' }
  Add-Par $lorem[1]
  Save-Doc 'letter'

  # 7. A report with chapters, a title page and page numbers of two kinds.
  New-Doc
  $n = $d.Styles.Item('Normal'); $n.Font.Name = 'Times New Roman'; $n.Font.Size = 12; $n.ParagraphFormat.LineSpacingRule = 1; $n.ParagraphFormat.SpaceAfter = 10
  $s.Font.Reset(); $s.ParagraphFormat.Reset()
  $d.PageSetup.LeftMargin = 85; $d.PageSetup.RightMargin = 71; $d.PageSetup.PaperSize = 7
  $d.PageSetup.DifferentFirstPageHeaderFooter = -1
  $sec = $d.Sections.Item(1)
  $sec.Headers.Item(1).Range.Text = "Water supply`t`tDraft"
  $f = $sec.Footers.Item(1).Range; $f.Text = 'Page '; $f.Collapse(0); $null = $d.Fields.Add($f, 33)
  $f = $sec.Footers.Item(1).Range; $f.InsertAfter(' of '); $f.Collapse(0); $null = $d.Fields.Add($f, 26)
  Add-Text '' 'Title'; $s.ParagraphFormat.Alignment = 1; $s.TypeText('Water supply of the district'); End-Par
  Add-Text ''; $s.ParagraphFormat.Alignment = 1; $s.Font.Italic = 1; $s.Font.ItalicBi = 1; $s.TypeText('Report of the engineers, 2025'); End-Par
  for ($c = 1; $c -le 4; $c++) {
    Add-Par "Chapter $c about the state of the pipes" 'Heading 1'
    for ($i = 0; $i -lt 3; $i++) { Add-Text ''; $s.ParagraphFormat.Alignment = 3; $s.TypeText($lorem[($c + $i) % 4] + ' ' + $lorem[($c + $i + 1) % 4] + ' ' + $lorem[($c + $i + 2) % 4]); End-Par }
    Add-Par "Costs in year $c" 'Heading 2'
    for ($i = 0; $i -lt 3; $i++) { Add-Text ''; $s.ParagraphFormat.Alignment = 3; $s.TypeText($lorem[($c + $i + 1) % 4] + ' ' + $lorem[($c + $i + 3) % 4]); End-Par }
    foreach ($t in 'New pipes of steel', 'A pump for the upper village', $lorem[0]) { Add-Par $t 'List Bullet' }
    Add-Par "Plans" 'Heading 3'
    for ($i = 0; $i -lt 4; $i++) { Add-Text ''; $s.ParagraphFormat.Alignment = 3; $s.TypeText($lorem[($c * $i + 1) % 4] + ' ' + $lorem[($i + 2) % 4]); End-Par }
  }
  Add-Text 'End of the report.'
  Save-Doc 'report'
} finally { $word.Quit([ref]0); [void][Runtime.InteropServices.Marshal]::ReleaseComObject($word) }
