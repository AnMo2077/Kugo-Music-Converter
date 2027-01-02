param(
    [string]$Toolchain = "stable-gnu",
    [switch]$Deploy,
    [string]$FfmpegPath = ""
)

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $repo

if (-not $env:CARGO_TARGET_DIR) {
    $env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA "KugoRustTarget"
}
if (-not $env:GPUI_FXC_PATH -and (Test-Path "C:\Users\AnMo\dev\rustup\fxc.exe")) {
    $env:GPUI_FXC_PATH = "C:\Users\AnMo\dev\rustup\fxc.exe"
}
if (Test-Path "C:\Users\AnMo\.cargo\bin") {
    $env:PATH = "C:\Users\AnMo\.cargo\bin;$env:PATH"
}
if (Test-Path "C:\Users\AnMo\dev\mingw\mingw64\bin") {
    $env:PATH = "C:\Users\AnMo\dev\mingw\mingw64\bin;$env:PATH"
}

$cargo = (Get-Command cargo -ErrorAction SilentlyContinue).Source
if (-not $cargo) { $cargo = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe" }
if (-not (Test-Path $cargo)) { throw "cargo not found. Install the Rust toolchain and add it to PATH." }

$toolchainArg = @()
if ($Toolchain) { $toolchainArg = @("+$Toolchain") }
& $cargo @toolchainArg build --release
if ($LASTEXITCODE -ne 0) { throw "Cargo release build failed (exit=$LASTEXITCODE)." }

$exe = Join-Path $env:CARGO_TARGET_DIR "release\KugoMusicConverter.exe"
if (-not (Test-Path $exe)) { throw "Build output missing: $exe" }

$dist = Join-Path $repo "dist"
New-Item -ItemType Directory -Force -Path $dist | Out-Null
Copy-Item -Force $exe (Join-Path $dist "KugoMusicConverter.exe")
Copy-Item -Force (Join-Path $repo "README.md") (Join-Path $dist "README.md")
$releaseDocs = @("README.md", "THIRD-PARTY-NOTICES.md", "COPYING", "PRIVACY.md", "VERSION")
foreach ($doc in $releaseDocs) {
    $sourceDoc = Join-Path $repo $doc
    if (Test-Path $sourceDoc) {
        Copy-Item -Force $sourceDoc (Join-Path $dist $doc)
    }
}
$ffmpegSource = Join-Path $repo "FFMPEG-SOURCE.md"
if (Test-Path $ffmpegSource) {
    Copy-Item -Force $ffmpegSource (Join-Path $dist "FFMPEG-SOURCE.md")
}
$ffmpegLicense = Join-Path $repo "FFMPEG-LICENSE.txt"
if (Test-Path $ffmpegLicense) {
    Copy-Item -Force $ffmpegLicense (Join-Path $dist "FFMPEG-LICENSE.txt")
}

# FFmpeg is intentionally not embedded in the Rust binary. Copy it beside the
# app so transcoding works out of the box; Copy/decrypt/tagging never need it.
if (-not $FfmpegPath) {
    if ($env:KUGO_FFMPEG -and (Test-Path $env:KUGO_FFMPEG)) {
        $FfmpegPath = $env:KUGO_FFMPEG
    }
}
if (-not $FfmpegPath) {
    $runtimeRoots = @(
        (Join-Path $env:LOCALAPPDATA "Kugo Music Converter\runtime"),
        (Join-Path $env:LOCALAPPDATA "Programs\Kugo Music Converter")
    )
    foreach ($root in $runtimeRoots) {
        if ($FfmpegPath) { break }
        if (Test-Path $root) {
            $found = Get-ChildItem -LiteralPath $root -Recurse -Filter "ffmpeg.exe" -ErrorAction SilentlyContinue |
                Select-Object -First 1
            if ($found) { $FfmpegPath = $found.FullName }
        }
    }
}
if ($FfmpegPath -and (Test-Path $FfmpegPath)) {
    Copy-Item -Force $FfmpegPath (Join-Path $dist "ffmpeg.exe")
    Write-Host "FFmpeg: $FfmpegPath"
} else {
    Write-Warning "FFmpeg not found. Copy/decrypt/tagging still works, but MP3/FLAC/WAV transcoding needs FFmpeg. Set KUGO_FFMPEG or rebuild with -FfmpegPath."
}

# Generate release checksums for every assembled asset. MD5SUMS.txt is attached
# to the GitHub Release and its contents are also embedded in the release body.
$checksumFiles = Get-ChildItem -LiteralPath $dist -File |
    Where-Object { $_.Name -notin @("MD5SUMS.txt", "SHA256SUMS.txt") } |
    Sort-Object Name
$md5Lines = foreach ($file in $checksumFiles) {
    "{0}  {1}" -f (Get-FileHash -LiteralPath $file.FullName -Algorithm MD5).Hash.ToLowerInvariant(), $file.Name
}
$sha256Lines = foreach ($file in $checksumFiles) {
    "{0}  {1}" -f (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant(), $file.Name
}
Set-Content -LiteralPath (Join-Path $dist "MD5SUMS.txt") -Value ($md5Lines -join "`n") -Encoding Ascii
Set-Content -LiteralPath (Join-Path $dist "SHA256SUMS.txt") -Value ($sha256Lines -join "`n") -Encoding Ascii
Write-Host "Checksums written: dist\MD5SUMS.txt and dist\SHA256SUMS.txt"

# 裸版（lite）：与全量版同一份可执行文件，但不含 ffmpeg.exe 及其溯源文件。
# 转码需要用户自备 FFmpeg（放到程序目录、设置 KUGO_FFMPEG 或放进 PATH）。
$lite = Join-Path $repo "dist-lite"
if (-not (Test-Path -LiteralPath $dist)) { throw "Full package directory is missing: $dist" }
if (Test-Path -LiteralPath $lite) { Remove-Item -LiteralPath $lite -Recurse -Force }
New-Item -ItemType Directory -Force -Path $lite | Out-Null
$fullOnly = @("ffmpeg.exe", "FFMPEG-LICENSE.txt", "FFMPEG-SOURCE.md", "MD5SUMS.txt", "SHA256SUMS.txt")
Get-ChildItem -LiteralPath $dist -File |
    Where-Object { $_.Name -notin $fullOnly } |
    ForEach-Object { Copy-Item -Force $_.FullName (Join-Path $lite $_.Name) }
$liteFiles = Get-ChildItem -LiteralPath $lite -File | Sort-Object Name
$liteMd5Lines = foreach ($file in $liteFiles) {
    "{0}  {1}" -f (Get-FileHash -LiteralPath $file.FullName -Algorithm MD5).Hash.ToLowerInvariant(), $file.Name
}
$liteSha256Lines = foreach ($file in $liteFiles) {
    "{0}  {1}" -f (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant(), $file.Name
}
Set-Content -LiteralPath (Join-Path $lite "MD5SUMS.txt") -Value ($liteMd5Lines -join "`n") -Encoding Ascii
Set-Content -LiteralPath (Join-Path $lite "SHA256SUMS.txt") -Value ($liteSha256Lines -join "`n") -Encoding Ascii
if (Test-Path (Join-Path $lite "ffmpeg.exe")) { throw "dist-lite must not contain ffmpeg.exe" }
Write-Host "Lite package written: dist-lite\ (no ffmpeg.exe)"

if ($Deploy) {
    $deployDir = Join-Path $env:LOCALAPPDATA "Programs\KugoStudio"
    New-Item -ItemType Directory -Force -Path $deployDir | Out-Null
    Get-Process KugoMusicConverter -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 500
    Copy-Item -Force (Join-Path $dist "KugoMusicConverter.exe") (Join-Path $deployDir "KugoMusicConverter.exe")
    Copy-Item -Force (Join-Path $repo "README.md") (Join-Path $deployDir "README.md")
    if (Test-Path (Join-Path $repo "THIRD-PARTY-NOTICES.md")) {
        Copy-Item -Force (Join-Path $repo "THIRD-PARTY-NOTICES.md") (Join-Path $deployDir "THIRD-PARTY-NOTICES.md")
    }
    if (Test-Path (Join-Path $dist "ffmpeg.exe")) {
        Copy-Item -Force (Join-Path $dist "ffmpeg.exe") (Join-Path $deployDir "ffmpeg.exe")
    }
    foreach ($checksum in @("MD5SUMS.txt", "SHA256SUMS.txt")) {
        if (Test-Path (Join-Path $dist $checksum)) {
            Copy-Item -Force (Join-Path $dist $checksum) (Join-Path $deployDir $checksum)
        }
    }
    Write-Host "Deployed to: $deployDir"
}

$hash = (Get-FileHash (Join-Path $dist "KugoMusicConverter.exe") -Algorithm SHA256).Hash
Write-Host "Release: $dist\KugoMusicConverter.exe"
Write-Host "SHA-256: $hash"
