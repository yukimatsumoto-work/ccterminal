# 作成したインストーラーに、擬似端末の部品2つが入る設定になっているかを確認する。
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

# 1. 部品2つを、アプリと同じ場所に置く
foreach ($file in 'conpty.dll', 'OpenConsole.exe') {
    $match = [regex]::Match($text, '(?m)^\s*File\s+/a\s+"/oname=' + [regex]::Escape($file) + '"\s+"([^"]+)"')
    if (-not $match.Success) { throw "入っていない: $file" }
    $source = $match.Groups[1].Value
    $expected = Join-Path $root "src-tauri\conpty\$file"
    if ((Get-FileHash -LiteralPath $source).Hash -ne (Get-FileHash -LiteralPath $expected).Hash) {
        throw "取得した部品と中身が違う: $file"
    }
    Write-Output "同梱: $file"
}

# 2. 利用者別のインストール（管理者の権限が不要）
if ($text -notmatch '(?m)^\s*!define INSTALLMODE "currentUser"') { throw '利用者別のインストールではない' }
Write-Output '利用者別のインストール: 設定あり'

# 3. 署名なし
$sign = (Get-AuthenticodeSignature -LiteralPath $setup).Status
if ($sign -ne 'NotSigned') { throw "署名の状態が想定と違う: $sign" }
$size = [math]::Round((Get-Item -LiteralPath $setup).Length / 1MB, 1)
Write-Output "署名なし、大きさ $size MB: $name"
