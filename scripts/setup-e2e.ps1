# 画面操作の試験に使う道具を、公式の配布元から .tools に取得する。
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$tauriDriver = '2.2.0'
$tools = Join-Path (Split-Path $PSScriptRoot -Parent) '.tools'
New-Item -ItemType Directory -Force -Path $tools | Out-Null

# 1. tauri-driver
$driver = Join-Path $tools 'bin\tauri-driver.exe'
$driverMarker = Join-Path $tools 'tauri-driver.txt'
if ((Test-Path -LiteralPath $driver) -and (Test-Path -LiteralPath $driverMarker) -and
    ([IO.File]::ReadAllText($driverMarker) -eq $tauriDriver)) {
    Write-Output "取得済み: tauri-driver $tauriDriver"
}
else {
    # cargo は経過を標準エラーに出すため、終了コードだけで判定する
    $ErrorActionPreference = 'Continue'
    & cargo install tauri-driver --version $tauriDriver --locked --root $tools
    $code = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($code -ne 0) { throw "tauri-driver の導入に失敗: 終了コード $code" }
    [IO.File]::WriteAllText($driverMarker, $tauriDriver)
    Write-Output "取得完了: tauri-driver $tauriDriver"
}

# 2. msedgedriver。画面の表示に使う WebView2 と同じ版が必要
$client = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
$version = @("HKLM:\SOFTWARE\WOW6432Node\$client", "HKCU:\Software\$client") |
    Where-Object { Test-Path $_ } |
    ForEach-Object { (Get-ItemProperty $_).pv } |
    Where-Object { $_ -and $_ -ne '0.0.0.0' } |
    Select-Object -First 1
if (-not $version) { throw 'WebView2 が見つからない' }

$edge = Join-Path $tools 'msedgedriver.exe'
if ((Test-Path -LiteralPath $edge) -and ((Get-Item -LiteralPath $edge).VersionInfo.ProductVersion -eq $version)) {
    Write-Output "取得済み: msedgedriver $version"
    exit 0
}

$work = Join-Path ([IO.Path]::GetTempPath()) ('ccterminal-e2e-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
try {
    $zip = Join-Path $work 'driver.zip'
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -Uri "https://msedgedriver.microsoft.com/$version/edgedriver_win64.zip" -OutFile $zip -UseBasicParsing
    Expand-Archive -LiteralPath $zip -DestinationPath $work
    $new = Join-Path $work 'msedgedriver.exe'
    $sign = Get-AuthenticodeSignature -LiteralPath $new
    if ($sign.Status -ne 'Valid' -or $sign.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') {
        throw "msedgedriver の署名を確認できない: $($sign.Status)"
    }
    Copy-Item -LiteralPath $new -Destination $edge -Force
    Write-Output "取得完了: msedgedriver $version（Microsoft の署名を確認）"
}
finally {
    Remove-Item -LiteralPath $work -Recurse -Force
}
