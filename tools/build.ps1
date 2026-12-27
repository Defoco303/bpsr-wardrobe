# 配布用インストーラーを作る。使い方: powershell -ExecutionPolicy Bypass -File tools\build.ps1
# そのままビルドすると、実行ファイルにこのPCのユーザー名を含むパスが残るので、別の文字に置き換える
$ErrorActionPreference = 'Stop'
$app = Split-Path $PSScriptRoot
$sep = [char]0x1f
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~$sep--remap-path-prefix=$app=app"
Push-Location $app
try { npx tauri build; if ($LASTEXITCODE) { exit $LASTEXITCODE } } finally { Pop-Location }
$out = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$app\src-tauri\target" }
$exe = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes("$out\release\bpsr-wardrobe.exe"))
if ($exe -match [regex]::Escape($env:USERNAME)) { throw "実行ファイルにユーザー名が残っています: $($Matches[0])" }
'ユーザー名は入っていません'
