# 擬似端末の部品（ConPTY）を公式の配布元から取得し、ハッシュ値を照合して src-tauri/conpty に置く。
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$version = '1.25.261218001'
$id = 'microsoft.windows.console.conpty'
$url = "https://api.nuget.org/v3-flatcontainer/$id/$version/$id.$version.nupkg"
# 配布元が公表している値（SHA512、Base64）
$expected = '1qE3NT/DoiVqTCjLiorAA96ZzGf1q5mHV1epbpf3TvqTiMwi5Vm2UlDg/SJJT43NWSQdmJIrLg2Ra+B9A/T1aQ=='
$entries = [ordered]@{
    'conpty.dll'      = 'runtimes/win-x64/native/conpty.dll'
    'OpenConsole.exe' = 'build/native/runtimes/x64/OpenConsole.exe'
}

$target = Join-Path (Split-Path $PSScriptRoot -Parent) 'src-tauri\conpty'
$marker = Join-Path $target 'version.txt'

function Get-FileState {
    $lines = @($version)
    foreach ($name in $entries.Keys) {
        $path = Join-Path $target $name
        if (-not (Test-Path -LiteralPath $path)) { return $null }
        $lines += "$name $((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash)"
    }
    return ($lines -join "`n")
}

if (Test-Path -LiteralPath $marker) {
    $saved = [IO.File]::ReadAllText($marker).Trim()
    if ($saved -eq (Get-FileState)) {
        Write-Output "取得済み: ConPTY $version"
        exit 0
    }
}

$work = Join-Path ([IO.Path]::GetTempPath()) ("ccterminal-conpty-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
try {
    $package = Join-Path $work 'conpty.zip'
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -Uri $url -OutFile $package -UseBasicParsing

    $sha = [Security.Cryptography.SHA512]::Create()
    $actual = [Convert]::ToBase64String($sha.ComputeHash([IO.File]::ReadAllBytes($package)))
    if ($actual -ne $expected) { throw "ハッシュ値の不一致: $actual" }

    New-Item -ItemType Directory -Force -Path $target | Out-Null
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($package)
    try {
        foreach ($name in $entries.Keys) {
            $entry = $zip.GetEntry($entries[$name])
            if ($null -eq $entry) { throw "配布物にファイルなし: $($entries[$name])" }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $target $name), $true)
        }
    }
    finally { $zip.Dispose() }

    [IO.File]::WriteAllText($marker, (Get-FileState))
    Write-Output "取得完了: ConPTY $version（ハッシュ値の一致を確認）"
}
finally {
    Remove-Item -LiteralPath $work -Recurse -Force
}
