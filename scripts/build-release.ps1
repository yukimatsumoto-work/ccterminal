# 配布用のインストーラーを作成し、中身を確認する。
# 実行ファイルに残る部品のパスから、作成した人のフォルダの名前を除く。
$ErrorActionPreference = 'Stop'

$root = Split-Path $PSScriptRoot -Parent
function Get-Folder($set, $default) {
    if ($set) { $set.TrimEnd('\') } else { Join-Path $env:USERPROFILE $default }
}
$names = [ordered]@{
    (Get-Folder $env:CARGO_HOME '.cargo')   = 'cargo'
    (Get-Folder $env:RUSTUP_HOME '.rustup') = 'rustup'
    $root                                   = 'ccterminal'
}
$flags = $names.Keys | ForEach-Object { "--remap-path-prefix=$_=$($names[$_])" }

$before = $env:CARGO_ENCODED_RUSTFLAGS
Push-Location $root
try {
    # パスに空白があっても分かれないように、専用の区切り文字を使う
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
    # cargo は経過を標準エラーに出すため、終了コードだけで判定する
    $ErrorActionPreference = 'Continue'
    & npm.cmd run tauri build
    $code = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($code -ne 0) { throw "作成に失敗: 終了コード $code" }
    & (Join-Path $PSScriptRoot 'check-bundle.ps1')
}
finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $before
    Pop-Location
}
