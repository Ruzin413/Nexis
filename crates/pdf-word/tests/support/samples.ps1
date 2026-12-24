# Writes documents with Word, each as .docx, as PDF without tags (as most
# programs write it) and with them (as Word does unless told otherwise):
#   $env:NX_OUT = 'C:\folder'; python tools/office.py any.docx --run samples.ps1 --limit 900
param($app, $doc)
$ErrorActionPreference = 'Stop'
$folder = $env:NX_OUT
$null = New-Item -ItemType Directory -Force "$folder\tagged", "$folder\plain", "$folder\word"
$word = $app
# The user's own settings come back at the end.
$own = @{}
foreach ($name in 'AutoFormatAsYouTypeApplyBulletedLists', 'AutoFormatAsYouTypeApplyNumberedLists', 'AutoFormatAsYouTypeReplaceQuotes', 'AutoFormatAsYouTypeReplaceHyperlinks', 'CheckSpellingAsYouType', 'CheckGrammarAsYouType') { $own[$name] = $word.Options.$name; $word.Options.$name = $false }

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
  $d.SaveAs2("$folder\word\$name.docx", 16)
  $d.ExportAsFixedFormat("$folder\plain\$name.pdf", 17, $false, 0, 0, 1, 1, 0, $false, $true, 0, $false, $true, $false)
  $d.ExportAsFixedFormat("$folder\tagged\$name.pdf", 17, $false, 0, 0, 1, 1, 0, $true, $true, 1, $true, $true, $false)
  $d.Close(0)
  Write-Output "saved $name"
}
$jpg = "$folder\picture.png"
Add-Type -AssemblyName System.Drawing
$b = New-Object System.Drawing.Bitmap 160, 100
for ($x = 0; $x -lt 160; $x++) { for ($y = 0; $y -lt 100; $y++) { $b.SetPixel($x, $y, [System.Drawing.Color]::FromArgb($x, 2 * $y, 120)) } }
$b.Save($jpg); $b.Dispose()

function Fill($t, $rows) { for ($i = 0; $i -lt $rows.Count; $i++) { for ($j = 0; $j -lt $rows[$i].Count; $j++) { if ($rows[$i][$j] -ne $null) { $t.Cell($i + 1, $j + 1).Range.Text = $rows[$i][$j] } } } }
# With names in $env:NX_ONLY only those are made.
function Sample([string]$name, [scriptblock]$make) {
  if ($env:NX_ONLY -and ($env:NX_ONLY -split ' ') -notcontains $name) { return }
  try { & $make } catch { Write-Output "FAILED ${name}, line $($_.InvocationInfo.ScriptLineNumber): $($_.Exception.Message)"; $d.Close(0) }
}

try {
  # Formats of text and paragraphs.
  Sample 'formats' {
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
  }

  # Lists.
  Sample 'lists' {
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
  }

  # Tables and a picture, with a header and page numbers.
  Sample 'tables' {
  New-Doc
  $sec = $d.Sections.Item(1)
  $sec.Headers.Item(1).Range.Text = 'Accounts of the office'
  $f = $sec.Footers.Item(1).Range
  $f.Text = 'Page '
  $f.Collapse(0); $null = $d.Fields.Add($f, 33)
  $sec.Footers.Item(1).Range.ParagraphFormat.Alignment = 1
  Add-Par 'Income and costs' 'Heading 1'
  Add-Par $lorem[0]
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
  }

  # Two columns below a title over the whole width.
  Sample 'columns' {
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
  }

  # Devanagari.
  Sample 'nepali' {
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
  }

  # A letter: another font, tabs, an address, page breaks.
  Sample 'letter' {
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
  }

  # A report with chapters, a title page and page numbers of two kinds.
  Sample 'report' {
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
  }

  # A report with contents, three levels of headings and captions.
  Sample 'contents' {
  New-Doc
  $sec = $d.Sections.Item(1)
  $sec.Headers.Item(1).Range.Text = 'School roofs in the hills'
  $sec.Headers.Item(1).Range.ParagraphFormat.Alignment = 2
  $f = $sec.Footers.Item(1).Range; $f.Collapse(0); $null = $d.Fields.Add($f, 33)
  $sec.Footers.Item(1).Range.ParagraphFormat.Alignment = 1
  Add-Par 'School roofs in the hills' 'Title'
  Add-Par 'What was found on the way, and what it will cost' 'Subtitle'
  Add-Par 'Contents' 'TOC Heading'
  $toc = $s.Start; End-Par
  $s.InsertBreak(7)
  for ($c = 1; $c -le 3; $c++) {
    Add-Par (@('Why roofs matter', 'How we looked', 'What comes next')[$c - 1]) 'Heading 1'
    Add-Par $lorem[$c % 4]
    Add-Par (@('Rain and noise', 'Tools', 'Money')[$c - 1]) 'Heading 2'
    Add-Par ($lorem[($c + 1) % 4] + ' ' + $lorem[$c % 4])
    Add-Par (@('In the monsoon', 'Ladders', 'Who pays')[$c - 1]) 'Heading 3'
    Add-Par ($lorem[($c + 2) % 4] + ' ' + $lorem[($c + 3) % 4])
    $null = $s.InlineShapes.AddPicture($jpg, $false, $true); End-Par
    Add-Par "Figure $c. A roof in village number $c" 'Caption'
    Add-Par $lorem[($c + 2) % 4]
    Add-Par $lorem[($c + 1) % 4] 'Quote'
    Add-Par $lorem[($c + 3) % 4]
  }
  Add-Text 'The report ends here.'
  $null = $d.TablesOfContents.Add($d.Range($toc, $toc), $true, 1, 3)
  $d.TablesOfContents.Item(1).Update()
  Save-Doc 'contents'
  }

  # Lists in three levels, of bullets and of numbers.
  Sample 'levels' {
  New-Doc
  Add-Par 'Plan of the week' 'Heading 1'
  foreach ($pair in @('Bullet', 1), @('Number', 2)) {
    $from = $s.Start; $levels = 1, 2, 3, 3, 2, 1, 2, 3, 1
    $texts = 'Before the start', 'Ask the neighbours', 'those above the road', $lorem[3], 'Write a list of tools', $lorem[1], 'Bring water', 'two cans for each group', 'Clean the place'
    foreach ($t in $texts) { Add-Par $t }
    $r = $d.Range($from, $s.Start - 1)
    $list = $d.ListTemplates.Add($true)
    for ($l = 1; $l -le 3; $l++) {
      $level = $list.ListLevels.Item($l)
      if ($pair[1] -eq 1) { $level.NumberFormat = [string][char](0x2022, 0x25E6, 0x25AA)[$l - 1]; $level.NumberStyle = 23; $level.Font.Name = 'Calibri' }
      else { $level.NumberFormat = "%$l" + ('.', ')', '.')[$l - 1]; $level.NumberStyle = (0, 4, 2)[$l - 1] }
      $level.NumberPosition = 18 * $l; $level.TextPosition = 18 * $l + 18; $level.TabPosition = 18 * $l + 18
    }
    $r.ListFormat.ApplyListTemplate($list, $false, 0)
    for ($i = 0; $i -lt 9; $i++) { $r.Paragraphs.Item($i + 1).Range.ListFormat.ListLevelNumber = $levels[$i] }
    $null = $s.EndKey(6); $s.Style = $d.Styles.Item('Normal'); $s.Range.ListFormat.RemoveNumbers(); $s.ParagraphFormat.Reset()
    Add-Par $lorem[0]
  }
  Add-Text 'That is all.'
  Save-Doc 'levels'
  }

  # Tables with joined cells, colours, and one over two pages.
  Sample 'colours' {
  New-Doc
  Add-Par 'Harvest' 'Heading 1'
  Add-Par $lorem[0]
  $t = $d.Tables.Add($s.Range, 6, 5); $t.Style = 'Table Grid'
  $rows = @(@('District', 'Rice', $null, 'Maize', $null), @($null, '2023', '2024', '2023', '2024'), @('Kaski', '410', '432', '120', '118'), @('Lamjung', '388', '391', '140', '152'), @('Tanahun', '512', '498', '96', '101'), @('Together', '1,310', '1,321', '356', '371')); Fill $t $rows
  for ($i = 1; $i -le 6; $i++) { for ($j = 2; $j -le 5; $j++) { $t.Cell($i, $j).Range.ParagraphFormat.Alignment = $(if ($i -le 2) { 1 } else { 2 }) } }
  foreach ($i in 1, 2) { $t.Rows.Item($i).Shading.BackgroundPatternColor = 7884319; $t.Rows.Item($i).Range.Font.Color = 16777215; $t.Rows.Item($i).Range.Font.Bold = 1 }
  $t.Rows.Item(4).Shading.BackgroundPatternColor = 15921906
  $t.Rows.Item(6).Shading.BackgroundPatternColor = 13431551; $t.Rows.Item(6).Range.Font.Bold = 1
  $t.Cell(1, 4).Merge($t.Cell(1, 5)); $t.Cell(1, 2).Merge($t.Cell(1, 3)); $t.Cell(1, 1).Merge($t.Cell(2, 1))
  $null = $s.EndKey(6)
  Add-Par $lorem[1]
  $t = $d.Tables.Add($s.Range, 5, 3); $t.Borders.Enable = 0
  $t.Borders.Item(-1).LineStyle = 1; $t.Borders.Item(-3).LineStyle = 1; $t.Rows.Item(1).Borders.Item(-3).LineStyle = 1
  $rows = @(@('Tool', 'Use', 'Price'), @('Hoe', 'For the terraces above the river, where no machine can go', '450'), @('Sickle', 'For rice', '300'), @('Basket', 'For carrying', '650'), @('Rope', 'For tying loads and animals', '120')); Fill $t $rows
  $t.Columns.Item(1).Width = 80; $t.Columns.Item(2).Width = 250; $t.Columns.Item(3).Width = 70
  for ($i = 1; $i -le 5; $i++) { $t.Cell($i, 3).Range.ParagraphFormat.Alignment = 2 }
  $t.Rows.Item(1).Range.Font.Bold = 1
  $null = $s.EndKey(6)
  Add-Par $lorem[2]
  $t = $d.Tables.Add($s.Range, 34, 4); $t.Style = 'Grid Table 4 - Accent 1'
  $names = 'Number', 'Village', 'What was sent', 'Weight'
  for ($j = 1; $j -le 4; $j++) { $t.Cell(1, $j).Range.Text = $names[$j - 1] }
  for ($i = 2; $i -le 34; $i++) { $t.Cell($i, 1).Range.Text = "$($i - 1)"; $t.Cell($i, 2).Range.Text = @('Ghandruk', 'Dhampus', 'Sikles')[$i % 3]; $t.Cell($i, 3).Range.Text = @('Seeds', 'Two sacks of lentils and one of beans for the school kitchen', 'Potatoes')[$i % 3]; $t.Cell($i, 4).Range.Text = "$($i * 7) kg" }
  $t.Rows.Item(1).HeadingFormat = -1
  $null = $s.EndKey(6)
  Add-Text 'After the long table.'
  Save-Doc 'colours'
  }

  # Footnotes on several pages.
  Sample 'footnotes' {
  New-Doc
  $n = $d.Styles.Item('Normal'); $n.Font.Name = 'Cambria'; $n.Font.Size = 11
  $d.Styles.Item('Footnote Text').Font.Name = 'Cambria'
  $s.Font.Reset(); $s.ParagraphFormat.Reset()
  Add-Par 'On old bridges' 'Heading 1'
  $notes = 'Seen in the spring of 1998.', 'The book of the engineer has another number, but the drawing shows this one, and both agree on the length of the ropes that were used.', 'Told by a carpenter.', 'See the map.', 'Not measured again since.', 'In the archive of the district.'
  for ($i = 0; $i -lt 9; $i++) {
    Add-Text ''; $s.ParagraphFormat.Alignment = 3; $s.TypeText($lorem[$i % 4] + ' ' + $lorem[($i + 1) % 4])
    if ($i -lt 6) { $note = $d.Footnotes.Add($s.Range); $note.Range.Text = $notes[$i]; $null = $s.EndKey(6) }
    $s.TypeText(' ' + $lorem[($i + 2) % 4]); End-Par
  }
  Add-Text 'Here it ends.'
  Save-Doc 'footnotes'
  }

  # Pictures beside text, one in it, and a text box.
  Sample 'pictures' {
  New-Doc
  Add-Par 'A walk to the lake' 'Heading 1'
  $here = $s.Range
  Add-Par ($lorem[0] + ' ' + $lorem[1])
  $p = $d.Shapes.AddPicture($jpg, $false, $true, 300, 0, 150, 94, $here); $p.WrapFormat.Type = 0; $p.RelativeVerticalPosition = 2; $p.RelativeHorizontalPosition = 2; $p.Left = 300; $p.Top = 4
  Add-Par ($lorem[2] + ' ' + $lorem[3])
  Add-Par 'By the water' 'Heading 2'
  $here = $s.Range
  Add-Par ($lorem[1] + ' ' + $lorem[2])
  $p = $d.Shapes.AddPicture($jpg, $false, $true, 0, 0, 120, 75, $here); $p.WrapFormat.Type = 0; $p.RelativeVerticalPosition = 2; $p.RelativeHorizontalPosition = 2; $p.Left = 0; $p.Top = 4
  Add-Par ($lorem[3] + ' ' + $lorem[0])
  Add-Text ''; $s.ParagraphFormat.Alignment = 1; $null = $s.InlineShapes.AddPicture($jpg, $false, $true); End-Par
  $here = $s.Range
  Add-Par ($lorem[0] + ' ' + $lorem[2])
  $b = $d.Shapes.AddTextbox(1, 320, 0, 130, 70, $here); $b.TextFrame.TextRange.Text = 'Boats go every hour until five.'; $b.WrapFormat.Type = 0; $b.RelativeVerticalPosition = 2; $b.RelativeHorizontalPosition = 2; $b.Left = 320; $b.Top = 4
  Add-Text $lorem[3]
  Save-Doc 'pictures'
  }

  # Nepali and English in one text.
  Sample 'mixed' {
  New-Doc
  $n = $d.Styles.Item('Normal'); $n.Font.Name = 'Calibri'; $n.Font.NameBi = 'Kokila'; $n.Font.Size = 11; $n.Font.SizeBi = 16
  foreach ($h in 'Heading 1', 'Heading 2') { $d.Styles.Item($h).Font.NameBi = 'Kokila'; $d.Styles.Item($h).Font.SizeBi = 22 }
  $s.Font.Reset()
  Add-Par 'Notice of the meeting / बैठकको सूचना' 'Heading 1'
  Add-Par ('The meeting is on Friday. ' + $nepali[1])
  Add-Par ($nepali[0] + ' Everybody is born free. ' + $nepali[2])
  Add-Par 'What to bring / के ल्याउने' 'Heading 2'
  foreach ($t in 'Citizenship नागरिकता प्रमाणपत्र', 'Two photos दुई प्रति फोटो', 'निवेदन with signature') { Add-Par $t 'List Number' }
  $rows = @(@('Name नाम', 'Office कार्यालय', 'Phone फोन'), @('Sita Sharma सीता शर्मा', 'जिल्ला प्रशासन कार्यालय', '०६१-५२१०००'), @('Hari हरि', 'Ward office वडा कार्यालय', '061-520000'))
  $t = $d.Tables.Add($s.Range, 3, 3); $t.Style = 'Table Grid'; Fill $t $rows
  $null = $s.EndKey(6)
  Add-Par $lorem[1]
  Add-Text 'धन्यवाद, thank you.'
  Save-Doc 'mixed'
  }

  # A letter of an office in Nepali.
  Sample 'office' {
  New-Doc
  $n = $d.Styles.Item('Normal'); $n.Font.Name = 'Mangal'; $n.Font.NameBi = 'Mangal'; $n.Font.Size = 11; $n.Font.SizeBi = 11; $n.ParagraphFormat.SpaceAfter = 6; $n.ParagraphFormat.LineSpacingRule = 0
  $s.Font.Reset()
  foreach ($t in 'नेपाल सरकार', 'जिल्ला प्रशासन कार्यालय, कास्की') { Add-Text ''; $s.ParagraphFormat.Alignment = 1; $s.Font.Bold = 1; $s.Font.BoldBi = 1; $s.TypeText($t); End-Par }
  Add-Text ''; $s.ParagraphFormat.Alignment = 2; $s.TypeText('मिति: २०८२/०९/०८'); End-Par
  Add-Text ''; $s.ParagraphFormat.Alignment = 1; $s.Font.Underline = 1; $s.TypeText('विषय: सम्पर्क कार्यालय सम्बन्धमा।'); End-Par
  Add-Text ''; $s.TypeText('श्री गाउँपालिका कार्यालय,'); End-Par
  Add-Text ''; $s.ParagraphFormat.Alignment = 3; $s.ParagraphFormat.FirstLineIndent = 36; $s.TypeText($nepali[1] + ' ' + $nepali[0]); End-Par
  Add-Text ''; $s.ParagraphFormat.Alignment = 3; $s.ParagraphFormat.FirstLineIndent = 36; $s.TypeText($nepali[2] + ' ' + $nepali[1]); End-Par
  foreach ($t in '१. विद्यालयको विवरण', '२. खर्चको फाँटवारी', '३. प्रमुखको हस्ताक्षर') { Add-Text ''; $s.ParagraphFormat.LeftIndent = 36; $s.TypeText($t); End-Par }
  Add-Text ''; $s.ParagraphFormat.Alignment = 2; $s.TypeText('प्रमुख जिल्ला अधिकारी')
  Save-Doc 'office'
  }

  # An invoice.
  Sample 'invoice' {
  New-Doc
  $n = $d.Styles.Item('Normal'); $n.Font.Name = 'Segoe UI'; $n.Font.Size = 9.5; $n.ParagraphFormat.SpaceAfter = 4; $n.ParagraphFormat.LineSpacingRule = 0
  $s.Font.Reset()
  $t = $d.Tables.Add($s.Range, 1, 2); $t.Borders.Enable = 0
  $null = $t.Cell(1, 1).Range.InlineShapes.AddPicture($jpg, $false, $true)
  $t.Cell(1, 2).Range.Text = "Lakeside Paper Works`rStreet 14, Pokhara`rVAT 600123456"
  $t.Cell(1, 2).Range.ParagraphFormat.Alignment = 2; $t.Cell(1, 2).Range.Paragraphs.Item(1).Range.Font.Bold = 1; $t.Cell(1, 2).Range.Paragraphs.Item(1).Range.Font.Size = 14
  $null = $s.EndKey(6)
  Add-Text ''; $s.ParagraphFormat.SpaceBefore = 18; $s.Font.Size = 20; $s.Font.Color = 10040064; $s.TypeText('INVOICE'); End-Par
  foreach ($x in "Number:`t2025-0143", "Date:`t8 December 2025", "Customer:`tGreen Valley School, Pokhara") { Add-Text ''; $null = $s.ParagraphFormat.TabStops.Add(80); $s.TypeText($x); End-Par }
  $t = $d.Tables.Add($s.Range, 5, 5); $t.Borders.Enable = 0
  $rows = @(@('No.', 'Description', 'Pieces', 'Price', 'Amount'), @('1', 'Exercise books, 100 pages', '240', '45.00', '10,800.00'), @('2', 'Pencils', '500', '8.50', '4,250.00'), @('3', 'Chalk, white, in boxes of a hundred', '12', '180.00', '2,160.00'), @('4', 'Delivery', '1', '600.00', '600.00')); Fill $t $rows
  $w = 30, 210, 60, 70, 80; for ($j = 1; $j -le 5; $j++) { $t.Columns.Item($j).Width = $w[$j - 1] }
  for ($i = 1; $i -le 5; $i++) { for ($j = 3; $j -le 5; $j++) { $t.Cell($i, $j).Range.ParagraphFormat.Alignment = 2 }; $t.Rows.Item($i).Borders.Item(-3).LineStyle = 1; $t.Rows.Item($i).Borders.Item(-3).Color = 12566463 }
  $t.Rows.Item(1).Range.Font.Bold = 1; $t.Rows.Item(1).Shading.BackgroundPatternColor = 15921906
  $null = $s.EndKey(6)
  foreach ($x in "Sum`t17,810.00", "VAT 13 %`t2,315.30", "To pay`t20,125.30") { Add-Text ''; $s.ParagraphFormat.LeftIndent = 300; $null = $s.ParagraphFormat.TabStops.Add(450, 2); if ($x[0] -eq 'T') { $s.Font.Bold = 1 }; $s.TypeText($x); End-Par }
  Add-Text ''; $s.ParagraphFormat.SpaceBefore = 24; $s.TypeText('Please pay within 30 days. Thank you for your order.'); End-Par
  Add-Text ''; $s.Font.Size = 8; $s.Font.Color = 8421504; $s.TypeText('Lakeside Bank, account 0012 3456 7890')
  Save-Doc 'invoice'
  }

  # A form to fill in by hand.
  Sample 'form' {
  New-Doc
  Add-Text '' 'Title'; $s.ParagraphFormat.Alignment = 1; $s.TypeText('Application for membership'); End-Par
  foreach ($x in 'Name', 'Address', 'Telephone') { Add-Text ''; $null = $s.ParagraphFormat.TabStops.Add(450, 0, 3); $s.TypeText("${x}: `t"); End-Par }
  Add-Par 'I want to be' 'Heading 2'
  foreach ($x in 'a full member', 'a member who pays only', 'a helper at events') { Add-Text ''; $s.ParagraphFormat.LeftIndent = 18; $s.TypeText([string][char]0x2610 + ' ' + $x); End-Par }
  $t = $d.Tables.Add($s.Range, 4, 2); $t.Style = 'Table Grid'; $t.Columns.Item(1).Width = 150; $t.Columns.Item(2).Width = 300
  Fill $t @(@('Date of birth', ''), @('Work', ''), @('Languages', ''), @('Remarks', '')); $t.Rows.Item(4).HeightRule = 1; $t.Rows.Item(4).Height = 70
  $null = $s.EndKey(6)
  Add-Par $lorem[3]
  Add-Text ''; $s.ParagraphFormat.SpaceBefore = 30; $null = $s.ParagraphFormat.TabStops.Add(250); $s.TypeText("Place and date`tSignature")
  Save-Doc 'form'
  }

  # Pages of a small book: hyphens, indents, two kinds of headers.
  Sample 'book' {
  New-Doc
  $d.PageSetup.PageWidth = 396; $d.PageSetup.PageHeight = 612; $d.PageSetup.LeftMargin = 50; $d.PageSetup.RightMargin = 45; $d.PageSetup.TopMargin = 60; $d.PageSetup.BottomMargin = 60
  $d.PageSetup.OddAndEvenPagesHeaderFooter = -1
  $n = $d.Styles.Item('Normal'); $n.Font.Name = 'Times New Roman'; $n.Font.Size = 10.5; $n.ParagraphFormat.SpaceAfter = 0; $n.ParagraphFormat.LineSpacingRule = 0; $n.ParagraphFormat.Alignment = 3; $n.ParagraphFormat.FirstLineIndent = 14
  $s.Font.Reset(); $s.ParagraphFormat.Reset(); $n.LanguageID = 1033; $d.AutoHyphenation = $true
  $sec = $d.Sections.Item(1)
  $sec.Headers.Item(1).Range.Text = 'The road'; $sec.Headers.Item(1).Range.ParagraphFormat.Alignment = 2
  $sec.Headers.Item(3).Range.Text = 'A small book'; $sec.Headers.Item(3).Range.ParagraphFormat.Alignment = 0
  foreach ($i in 1, 3) { $f = $sec.Footers.Item($i).Range; $f.ParagraphFormat.Alignment = 1; $f.Collapse(0); $null = $d.Fields.Add($f, 33) }
  for ($c = 1; $c -le 2; $c++) {
    Add-Text ''; $s.ParagraphFormat.Alignment = 1; $s.ParagraphFormat.FirstLineIndent = 0; $s.ParagraphFormat.SpaceBefore = 40; $s.ParagraphFormat.SpaceAfter = 20; $s.Font.Size = 16; $s.TypeText(@('One', 'Two')[$c - 1]); End-Par
    for ($i = 0; $i -lt 14; $i++) { Add-Par ($lorem[($i * $c) % 4] + ' ' + $lorem[($i + 1) % 4] + $(if ($i % 3) { '' } else { ' ' + $lorem[($i + 2) % 4] })) }
    if ($c -eq 1) { $s.InsertBreak(7) }
  }
  Add-Text 'The end.'
  Save-Doc 'book'
  }

  # Three columns, then a turned page with a wide table.
  Sample 'sections' {
  New-Doc
  Add-Par 'News of the valley' 'Title'
  $s.InsertBreak(3); $d.Sections.Item(2).PageSetup.TextColumns.SetCount(3)
  foreach ($i in 0..5) { if ($i % 2 -eq 0) { Add-Par (@('Water', 'Roads', 'Schools')[$i / 2]) 'Heading 2' }; Add-Par $lorem[$i % 4] }
  $s.InsertBreak(2); $s.PageSetup.TextColumns.SetCount(1); $s.PageSetup.Orientation = 1
  Add-Par 'Numbers of the year' 'Heading 1'
  $t = $d.Tables.Add($s.Range, 8, 9); $t.Style = 'Table Grid'
  for ($i = 1; $i -le 8; $i++) { for ($j = 1; $j -le 9; $j++) { $t.Cell($i, $j).Range.Text = $(if ($i -eq 1) { "Col $j" } else { "$($i * $j * 13)" }) } }
  $null = $s.EndKey(6)
  Add-Text $lorem[0]
  Save-Doc 'sections'
  }

  # Footnotes that count anew on each page, one over two pages, and raised numbers that are none.
  Sample 'notes' {
    New-Doc
    $d.Footnotes.NumberingRule = 2
    Add-Par 'Measured fields' 'Heading 1'
    for ($i = 0; $i -lt 12; $i++) {
      Add-Text ''; $s.TypeText($lorem[$i % 4])
      if ($i -in 1, 3, 4, 8, 9) {
        $text = if ($i -eq 4) { ($lorem + $lorem + $lorem + $lorem) -join ' ' } else { "Note to part $i, as told by the farmers." }
        $note = $d.Footnotes.Add($s.Range); $note.Range.Text = $text; $null = $s.EndKey(6)
      }
      $s.TypeText(' The field has 20 m'); $s.Font.Superscript = 1; $s.TypeText('2'); $s.Font.Superscript = 0
      $s.TypeText(' and is the 1'); $s.Font.Superscript = 1; $s.TypeText('st'); $s.Font.Superscript = 0
      $s.TypeText(' of its kind. ' + $lorem[($i + 1) % 4]); End-Par
    }
    Add-Text 'No more fields.'
    Save-Doc 'notes'
  }

  # Footnotes with signs, and with Nepali digits.
  Sample 'signs' {
    New-Doc
    Add-Par 'Old songs' 'Heading 1'
    $signs = '*', [string][char]0x2020, [string][char]0x2021
    for ($i = 0; $i -lt 3; $i++) {
      Add-Text ''; $s.TypeText($lorem[$i])
      $note = $d.Footnotes.Add($s.Range, $signs[$i]); $note.Range.Text = "Sung in village $i."; $null = $s.EndKey(6)
      $s.TypeText(' ' + $lorem[$i + 1]); End-Par
    }
    Add-Text 'The songs end.'
    Save-Doc 'signs'
  }
  Sample 'nepalinotes' {
    New-Doc
    $n = $d.Styles.Item('Normal'); $n.Font.Name = 'Mangal'; $n.Font.NameBi = 'Mangal'
    $s.Font.Reset(); $d.Footnotes.NumberStyle = 51
    for ($i = 0; $i -lt 3; $i++) {
      Add-Text ''; $s.TypeText($nepali[$i])
      $note = $d.Footnotes.Add($s.Range); $note.Range.Text = @('पहिलो टिप्पणी यहाँ छ।', 'दोस्रो टिप्पणी, कार्यालयबाट।', 'तेस्रो टिप्पणी।')[$i]; $null = $s.EndKey(6)
      $s.TypeText(' ' + $nepali[($i + 1) % 3]); End-Par
    }
    Add-Text 'समाप्त।'
    Save-Doc 'nepalinotes'
  }

  # Notes at the end.
  Sample 'endnotes' {
    New-Doc
    Add-Par 'Rivers' 'Heading 1'
    for ($i = 0; $i -lt 7; $i++) {
      Add-Text ''; $s.TypeText($lorem[$i % 4] + ' ' + $lorem[($i + 1) % 4])
      if ($i -lt 4) { $note = $d.Endnotes.Add($s.Range); $note.Range.Text = @('In the old atlas.', $lorem[3], 'Measured in May.', 'By boat.')[$i]; $null = $s.EndKey(6) }
      $s.TypeText(' ' + $lorem[($i + 2) % 4]); End-Par
    }
    Add-Text 'All rivers end in the sea.'
    Save-Doc 'endnotes'
  }
} finally { foreach ($name in $own.Keys) { $word.Options.$name = $own[$name] } }
