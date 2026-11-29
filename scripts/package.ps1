param(
    [switch]$SkipBuild,
    [string]$Executable,
    [string]$NsisCompiler,
    [string]$OutputDirectory,
    [string]$SignPfxPath,
    [string]$SignPfxPassword,
    [string]$SignThumbprint,
    [string]$TimestampUrl = 'http://timestamp.digicert.com'
)
$ErrorActionPreference = 'Stop'

function Resolve-SignTool {
    $cmd = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $kitsRoot = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    if (Test-Path -LiteralPath $kitsRoot) {
        $found = Get-ChildItem -Path $kitsRoot -Filter signtool.exe -Recurse -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '\\x64\\signtool\.exe$' } |
            Sort-Object FullName -Descending |
            Select-Object -First 1
        if ($found) { return $found.FullName }
    }
    throw 'signtool.exe not found; install Windows 10/11 SDK to sign binaries'
}

function Invoke-CodeSign([string]$TargetPath) {
    if (-not $SignPfxPath -and -not $SignThumbprint) { return }
    $signTool = Resolve-SignTool
    $argsList = @('sign', '/fd', 'SHA256', '/tr', $TimestampUrl, '/td', 'SHA256')
    if ($SignPfxPath) {
        if (-not (Test-Path -LiteralPath $SignPfxPath)) { throw "PFX file not found: $SignPfxPath" }
        $argsList += @('/f', $SignPfxPath)
        if ($SignPfxPassword) { $argsList += @('/p', $SignPfxPassword) }
    } else {
        $argsList += @('/sha1', $SignThumbprint)
    }
    $argsList += $TargetPath
    & $signTool @argsList
    if ($LASTEXITCODE -ne 0) { throw "Authenticode signing failed for $TargetPath" }
}

$projectRoot = Split-Path $PSScriptRoot -Parent
Push-Location $projectRoot
try {
    $version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
    # 发布版不嵌入构建机器的用户目录和项目路径：依赖源码路径换成中性前缀，PDB 只记文件名。
    # 用 CARGO_ENCODED_RUSTFLAGS（\x1f 分隔）避免路径里的空格被拆开；它会覆盖 .cargo/config.toml 的 rustflags，所以带上 crt-static。
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $targetDirectory = if ($env:CARGO_TARGET_DIR) { [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR) } else { Join-Path $projectRoot 'target' }
    $privatePaths = @($targetDirectory, $projectRoot, $cargoHome, $env:USERPROFILE) | Where-Object { $_ } | Select-Object -Unique
    $env:CARGO_ENCODED_RUSTFLAGS = @('-C', 'target-feature=+crt-static', "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$projectRoot=auraisle", '-C', 'link-arg=/PDBALTPATH:%_PDB%') -join [char]0x1f
    if ($env:CARGO_TARGET_DIR) { $env:CARGO_ENCODED_RUSTFLAGS += [string][char]0x1f + "--remap-path-prefix=$targetDirectory=target" }
    if (-not $SkipBuild) {
        $env:CARGO_BUILD_JOBS = '3'
        $originalCL = $env:CL
        $originalTestBuild = $env:DAOZAI_TEST_BUILD
        try {
            Remove-Item Env:DAOZAI_TEST_BUILD -ErrorAction SilentlyContinue
            $trimFlags = $privatePaths | ForEach-Object { '"/d1trimfile:' + $_ + '"' }
            $env:CL = (@($originalCL) + $trimFlags) -join ' '
            cargo +stable-x86_64-pc-windows-msvc build --locked --offline --release --features sdk-js,sdk-material --bin AuraIsle --target x86_64-pc-windows-msvc
            if ($LASTEXITCODE -ne 0) { throw 'Release build failed' }
        } finally {
            $env:CL = $originalCL
            $env:DAOZAI_TEST_BUILD = $originalTestBuild
        }
    }
    if (-not $Executable) {
        $Executable = Join-Path $targetDirectory 'x86_64-pc-windows-msvc\release\AuraIsle.exe'
    }
    $binary = Get-Item -LiteralPath $Executable
    & (Join-Path $PSScriptRoot 'check-runtime.ps1') -Executable $binary.FullName
    if ($binary.VersionInfo.FileVersion -ne $version -and $binary.VersionInfo.FileVersion -ne "$version.0") { throw 'Executable version mismatch' }
    $content = [Text.Encoding]::UTF8.GetString([IO.File]::ReadAllBytes($binary.FullName))
    foreach ($private in @($env:USERPROFILE, $projectRoot)) {
        if ($private -and $content.Contains($private)) { throw "Executable embeds a build-machine path: $private" }
    }
    if (-not $NsisCompiler) {
        $compiler = Get-Command makensis.exe -ErrorAction SilentlyContinue
        if ($compiler) { $NsisCompiler = $compiler.Source }
        elseif ($env:NSIS_HOME) { $NsisCompiler = Join-Path $env:NSIS_HOME 'makensis.exe' }
        else { $NsisCompiler = Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe' }
    }
    if (-not (Test-Path -LiteralPath $NsisCompiler)) { throw 'NSIS compiler not found; install NSIS or pass -NsisCompiler' }
    $packageName = "AuraIsle-v$version-windows-x64"
    if (-not $OutputDirectory) { $OutputDirectory = Join-Path $projectRoot 'dist' }
    $outputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
    New-Item -ItemType Directory -Path $outputDirectory -Force | Out-Null
    $stagingDirectory = Join-Path $outputDirectory $packageName
    if (Test-Path -LiteralPath $stagingDirectory) { Remove-Item -LiteralPath $stagingDirectory -Recurse -Force }
    New-Item -ItemType Directory -Path $stagingDirectory -Force | Out-Null
    Copy-Item -LiteralPath $binary.FullName -Destination (Join-Path $stagingDirectory 'AuraIsle.exe')
    Invoke-CodeSign (Join-Path $stagingDirectory 'AuraIsle.exe')
    @('LICENSE','THIRD_PARTY_NOTICES.txt') | ForEach-Object {
        Copy-Item -LiteralPath (Join-Path $projectRoot $_) -Destination $stagingDirectory -Recurse
    }
    $setup = Join-Path $outputDirectory "AuraIsle-Setup-v$version-x64.exe"
    if (Test-Path -LiteralPath $setup) { Remove-Item -LiteralPath $setup -Force }
    & $NsisCompiler /V2 /WX "/DAPP_VERSION=$version" "/DPROJECT_DIR=$projectRoot" "/DSOURCE_EXE=$($stagingDirectory)\AuraIsle.exe" "/DOUTPUT_FILE=$setup" (Join-Path $projectRoot 'installer\setup.nsi')
    if ($LASTEXITCODE -ne 0) { throw 'Installer build failed' }
    Invoke-CodeSign $setup
    $archive = Join-Path $outputDirectory "$packageName.zip"
    if (Test-Path -LiteralPath $archive) { Remove-Item -LiteralPath $archive -Force }
    Compress-Archive -LiteralPath $stagingDirectory -DestinationPath $archive
    @($setup, $archive) | ForEach-Object {
        $checksum = (Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash.ToLowerInvariant()
        "$checksum  $([IO.Path]::GetFileName($_))"
    } | Set-Content -LiteralPath (Join-Path $outputDirectory 'SHA256SUMS.txt') -Encoding ascii
    Write-Output $setup
    Write-Output $archive
} finally { Pop-Location }
