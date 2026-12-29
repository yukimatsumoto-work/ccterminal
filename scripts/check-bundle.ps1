# 作成したインストーラーに、擬似端末の部品2つとライセンス表示が入る設定になっているかを確認する。
$ErrorActionPreference = 'Stop'

$root = Split-Path $PSScriptRoot -Parent
$release = Join-Path $root 'src-tauri\target\release'
$conf = Get-Content -LiteralPath (Join-Path $root 'src-tauri\tauri.conf.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$name = '{0}_{1}_x64-setup.exe' -f $conf.productName, $conf.version
$setup = Join-Path $release "bundle\nsis\$name"
$script = Join-Path $release 'nsis\x64\installer.nsi'
foreach ($path in $setup, $script) {
    if (-not (Test-Path -LiteralPath $path)) { throw "見つからない: $path" }
}
if ((Get-Item -LiteralPath $setup).LastWriteTime -lt (Get-Item -LiteralPath $script).LastWriteTime) {
    throw 'インストーラーが、作成の手順より古い'
}
$text = [IO.File]::ReadAllText($script)

# 1. 部品2つとライセンス表示を、アプリと同じ場所に置く
$files = [ordered]@{
    'conpty.dll'              = 'src-tauri\conpty\conpty.dll'
    'OpenConsole.exe'         = 'src-tauri\conpty\OpenConsole.exe'
    'THIRD-PARTY-NOTICES.txt' = 'src-tauri\THIRD-PARTY-NOTICES.txt'
}
foreach ($file in $files.Keys) {
    $match = [regex]::Match($text, '(?m)^\s*File\s+/a\s+"/oname=' + [regex]::Escape($file) + '"\s+"([^"]+)"')
    if (-not $match.Success) { throw "入っていない: $file" }
    $source = $match.Groups[1].Value
    $expected = Join-Path $root $files[$file]
    if ((Get-FileHash -LiteralPath $source).Hash -ne (Get-FileHash -LiteralPath $expected).Hash) {
        throw "元のファイルと中身が違う: $file"
    }
    Write-Output "同梱: $file"
}

node (Join-Path $PSScriptRoot 'make-notices.mjs') --check
if ($LASTEXITCODE -ne 0) { throw 'ライセンス表示が古い' }

# 2. 利用者別のインストール（管理者の権限が不要）
if ($text -notmatch '(?m)^\s*!define INSTALLMODE "currentUser"') { throw '利用者別のインストールではない' }
Write-Output '利用者別のインストール: 設定あり'

# 3. 署名なし
$sign = (Get-AuthenticodeSignature -LiteralPath $setup).Status
if ($sign -ne 'NotSigned') { throw "署名の状態が想定と違う: $sign" }
$size = [math]::Round((Get-Item -LiteralPath $setup).Length / 1MB, 1)
Write-Output "署名なし、大きさ $size MB: $name"
