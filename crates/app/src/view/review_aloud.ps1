# Speaks with the voices of Windows. Reads one command a line as JSON and
# answers with lines: voice, ready, at, done. Ends when its input does.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$out = [Console]::Out
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
foreach ($v in $s.GetInstalledVoices()) {
    if ($v.Enabled) { $out.WriteLine('voice ' + $v.VoiceInfo.Culture.Name + ' ' + $v.VoiceInfo.Name) }
}
[void](Register-ObjectEvent $s SpeakProgress -SourceIdentifier at)
[void](Register-ObjectEvent $s SpeakCompleted -SourceIdentifier done)
$out.WriteLine('ready')
$out.Flush()
$in = New-Object System.IO.StreamReader([Console]::OpenStandardInput())
$next = $in.ReadLineAsync()
$prompt = $null
$id = 0
while ($true) {
    if ($next.IsCompleted) {
        $line = $next.Result
        if ($null -eq $line) { break }
        $m = ConvertFrom-Json $line
        if ($m.do -eq 'pause') { $s.Pause() }
        elseif ($m.do -eq 'go') { $s.Resume() }
        else {
            $prompt = $null
            $s.SpeakAsyncCancelAll()
            if ($s.State -eq 'Paused') { $s.Resume() }
            if ($m.do -eq 'say') {
                if ($m.voice) { $s.SelectVoice($m.voice) }
                $s.Rate = $m.rate
                $id = $m.id
                $prompt = New-Object System.Speech.Synthesis.Prompt($m.text)
                [void]$s.SpeakAsync($prompt)
            }
        }
        $next = $in.ReadLineAsync()
    }
    foreach ($e in @(Get-Event)) {
        $a = $e.SourceEventArgs
        if ($null -ne $prompt -and [object]::ReferenceEquals($a.Prompt, $prompt)) {
            if ($e.SourceIdentifier -eq 'at') {
                $out.WriteLine('at ' + $id + ' ' + $a.CharacterPosition + ' ' + $a.CharacterCount)
            } else {
                $prompt = $null
                $out.WriteLine('done ' + $id)
            }
            $out.Flush()
        }
        Remove-Event -EventIdentifier $e.EventIdentifier
    }
    Start-Sleep -Milliseconds 15
}
$s.SpeakAsyncCancelAll()
