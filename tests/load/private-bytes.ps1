# 画面のプログラムとその子の専有メモリ（Private Bytes）の合計。Claude Code とその子は除く。
# -Root: 画面のプログラムの番号。-Known: 計測の前から動いていたプログラムの番号（Windows Terminal の部品を見分けるため）
param([Parameter(Mandatory)][int]$Root, [string]$Known = '')

$all = Get-CimInstance Win32_Process
$children = $all | Group-Object ParentProcessId -AsHashTable
$first = $all | Where-Object ProcessId -eq $Root
if (-not $first) { throw "プログラムがない: $Root" }

$queue = [Collections.Queue]::new()
$queue.Enqueue($first)
$found = @()
$sessions = 0
while ($queue.Count) {
  $program = $queue.Dequeue()
  if ($program.Name -eq 'claude.exe') { $sessions++; continue }
  $found += $program
  foreach ($child in @($children[[uint32]$program.ProcessId])) {
    # 番号は使い回されるため、親より後に始まったものだけを子とみなす
    if ($child -and $child.CreationDate -ge $program.CreationDate) { $queue.Enqueue($child) }
  }
}
# Windows Terminal の擬似端末の部品は、別の親で動くことがある
if ($first.Name -eq 'WindowsTerminal.exe') {
  $before = $Known -split ',' | Where-Object { $_ } | ForEach-Object { [uint32]$_ }
  $ids = $found.ProcessId
  $found += $all | Where-Object { $_.Name -eq 'OpenConsole.exe' -and $before -notcontains $_.ProcessId -and $ids -notcontains $_.ProcessId }
}

$detail = @($found | Group-Object Name | ForEach-Object {
  [pscustomobject]@{ name = $_.Name; count = $_.Count; mb = [math]::Round(($_.Group | Measure-Object PrivatePageCount -Sum).Sum / 1MB, 1) }
})
$total = [math]::Round(($found | Measure-Object PrivatePageCount -Sum).Sum / 1MB, 1)
[pscustomobject]@{ mb = $total; sessions = $sessions; detail = $detail } | ConvertTo-Json -Compress -Depth 3
