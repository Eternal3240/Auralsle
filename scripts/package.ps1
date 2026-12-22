param(
    [switch]$SkipBuild,
    [switch]$Fast,
    [switch]$FullCheck,
    [int]$Jobs = [Environment]::ProcessorCount,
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
    $cargoHome = if ($env:CARGO_HOME) { [IO.Path]::GetFullPath($env:CARGO_HOME) } elseif ($env:USERPROFILE) { Join-Path ([IO.Path]::GetFullPath($env:USERPROFILE)) '.cargo' } else { $null }
    $rustupHome = if ($env:RUSTUP_HOME) { [IO.Path]::GetFullPath($env:RUSTUP_HOME) } elseif ($env:USERPROFILE) { Join-Path ([IO.Path]::GetFullPath($env:USERPROFILE)) '.rustup' } else { $null }
    $userProfile = if ($env:USERPROFILE) { [IO.Path]::GetFullPath($env:USERPROFILE) } else { $null }
    $targetDirectory = if ($env:CARGO_TARGET_DIR) { [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR) } else { Join-Path $projectRoot 'target' }
    $privatePaths = @($targetDirectory, $projectRoot, $cargoHome, $rustupHome, $userProfile) | Where-Object { $_ } | Select-Object -Unique
    $rustflagsList = @('-C', 'target-feature=+crt-static')
    if ($userProfile) { $rustflagsList += "--remap-path-prefix=$userProfile=user" }
    if ($cargoHome) { $rustflagsList += "--remap-path-prefix=$cargoHome=cargo" }
    if ($rustupHome) { $rustflagsList += "--remap-path-prefix=$rustupHome=rustup" }
    $rustflagsList += "--remap-path-prefix=$projectRoot=auraisle"
    $rustflagsList += "--remap-path-prefix=$targetDirectory=target"
    $rustflagsList += @('-C', 'link-arg=/PDBALTPATH:%_PDB%')
    $originalEncodedRustflags = $env:CARGO_ENCODED_RUSTFLAGS
    $originalRustflags = $env:RUSTFLAGS
    $originalBuildJobs = $env:CARGO_BUILD_JOBS
    try {
        Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
        $env:CARGO_ENCODED_RUSTFLAGS = $rustflagsList -join [char]0x1f
        if (-not $SkipBuild) {
            $effectiveJobs = if ($Jobs -gt 0) { $Jobs } else { [Environment]::ProcessorCount }
            $env:CARGO_BUILD_JOBS = "$effectiveJobs"
            $originalCL = $env:CL
            $originalAuralsleTestBuild = $env:AURALSLE_TEST_BUILD
            $originalDaozaiTestBuild = $env:DAOZAI_TEST_BUILD
            try {
                Remove-Item Env:AURALSLE_TEST_BUILD -ErrorAction SilentlyContinue
                Remove-Item Env:DAOZAI_TEST_BUILD -ErrorAction SilentlyContinue
                $trimFlags = $privatePaths | ForEach-Object { '"/d1trimfile:' + $_ + '"' }
                $clParts = @()
                if ($originalCL) { $clParts += $originalCL }
                $clParts += $trimFlags
                $env:CL = $clParts -join ' '
                if ($Fast) {
                    cargo +stable-x86_64-pc-windows-msvc build --locked --offline --profile release-fast -j $effectiveJobs --features sdk-js,sdk-material --bin AuraIsle --bin aura --target x86_64-pc-windows-msvc
                    if ($LASTEXITCODE -ne 0) { throw 'Fast release build failed' }
                } else {
                    if ($FullCheck) {
                        cargo +stable-x86_64-pc-windows-msvc check --locked --offline --all-targets -j $effectiveJobs --features sdk-js,sdk-material --target x86_64-pc-windows-msvc
                        if ($LASTEXITCODE -ne 0) { throw 'cargo check failed, aborting package' }
                    }
                    cargo +stable-x86_64-pc-windows-msvc build --locked --offline --release -j $effectiveJobs --features sdk-js,sdk-material --bin AuraIsle --bin aura --target x86_64-pc-windows-msvc
                    if ($LASTEXITCODE -ne 0) { throw 'Release build failed' }
                }
            } finally {
                if ($null -ne $originalCL) { $env:CL = $originalCL } else { Remove-Item Env:CL -ErrorAction SilentlyContinue }
                if ($null -ne $originalAuralsleTestBuild) { $env:AURALSLE_TEST_BUILD = $originalAuralsleTestBuild } else { Remove-Item Env:AURALSLE_TEST_BUILD -ErrorAction SilentlyContinue }
                if ($null -ne $originalDaozaiTestBuild) { $env:DAOZAI_TEST_BUILD = $originalDaozaiTestBuild } else { Remove-Item Env:DAOZAI_TEST_BUILD -ErrorAction SilentlyContinue }
            }
        }
    } finally {
        if ($null -ne $originalEncodedRustflags) { $env:CARGO_ENCODED_RUSTFLAGS = $originalEncodedRustflags } else { Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue }
        if ($null -ne $originalRustflags) { $env:RUSTFLAGS = $originalRustflags } else { Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue }
        if ($null -ne $originalBuildJobs) { $env:CARGO_BUILD_JOBS = $originalBuildJobs } else { Remove-Item Env:CARGO_BUILD_JOBS -ErrorAction SilentlyContinue }
    }
    if (-not $Executable) {
        $profileDir = if ($Fast) { 'release-fast' } else { 'release' }
        $Executable = Join-Path $targetDirectory "x86_64-pc-windows-msvc\$profileDir\AuraIsle.exe"
    }
    $binary = Get-Item -LiteralPath $Executable
    $AuraExecutable = Join-Path (Split-Path -Parent $binary.FullName) 'aura.exe'
    $auraBinary = Get-Item -LiteralPath $AuraExecutable
    $userLeaf = if ($userProfile) { Split-Path -Leaf $userProfile } else { $null }
    $extraTokens = if ($env:AURAISLE_FORBIDDEN_TOKENS) { $env:AURAISLE_FORBIDDEN_TOKENS -split '[;,]' } else { @() }
    $scanTargets = (@($privatePaths) + @($env:USERNAME, $userLeaf) + @($extraTokens)) |
        Where-Object { $_ -and $_.Length -ge 3 } |
        Select-Object -Unique
    foreach ($binItem in @($binary, $auraBinary)) {
        & (Join-Path $PSScriptRoot 'check-runtime.ps1') -Executable $binItem.FullName
        if ($LASTEXITCODE -ne 0) { throw "Runtime check failed for $($binItem.Name)" }
        $fv = $binItem.VersionInfo.FileVersion
        if ($fv -ne $version -and $fv -ne "$version.0") { throw "Executable ($($binItem.Name)) version mismatch (expected $version, got $fv)" }
        $bytes = [IO.File]::ReadAllBytes($binItem.FullName)
        foreach ($encoding in @([Text.Encoding]::UTF8, [Text.Encoding]::Unicode)) {
            $content = $encoding.GetString($bytes).Replace('/', '\')
            foreach ($target in $scanTargets) {
                $needle = $target.Replace('/', '\')
                if ($needle -and $content.IndexOf($needle, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                    throw "Executable ($($binItem.Name)) embeds forbidden path or token ($($encoding.WebName)): $target"
                }
            }
        }
    }
    if (-not $NsisCompiler) {
        $compiler = Get-Command makensis.exe -ErrorAction SilentlyContinue
        if ($compiler) { $NsisCompiler = $compiler.Source }
        elseif ($env:NSIS_HOME -and (Test-Path -LiteralPath (Join-Path $env:NSIS_HOME 'makensis.exe'))) { $NsisCompiler = Join-Path $env:NSIS_HOME 'makensis.exe' }
        elseif (Test-Path -LiteralPath (Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe')) { $NsisCompiler = Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe' }
        elseif (Test-Path -LiteralPath (Join-Path $env:ProgramFiles 'NSIS\makensis.exe')) { $NsisCompiler = Join-Path $env:ProgramFiles 'NSIS\makensis.exe' }
        else { $NsisCompiler = Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe' }
    }
    if (-not (Test-Path -LiteralPath $NsisCompiler -PathType Leaf)) { throw 'NSIS compiler not found; install NSIS or pass -NsisCompiler' }
    $packageName = "AuraIsle-v$version-windows-x64"
    if (-not $OutputDirectory) { $OutputDirectory = Join-Path $projectRoot 'dist' }
    $outputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
    New-Item -ItemType Directory -Path $outputDirectory -Force | Out-Null
    $stagingDirectory = Join-Path $outputDirectory $packageName
    if (Test-Path -LiteralPath $stagingDirectory) { Remove-Item -LiteralPath $stagingDirectory -Recurse -Force }
    New-Item -ItemType Directory -Path $stagingDirectory -Force | Out-Null
    Copy-Item -LiteralPath $binary.FullName -Destination (Join-Path $stagingDirectory 'AuraIsle.exe')
    Copy-Item -LiteralPath $auraBinary.FullName -Destination (Join-Path $stagingDirectory 'aura.exe')
    Invoke-CodeSign (Join-Path $stagingDirectory 'AuraIsle.exe')
    Invoke-CodeSign (Join-Path $stagingDirectory 'aura.exe')
    @('LICENSE','THIRD_PARTY_NOTICES.txt') | ForEach-Object {
        Copy-Item -LiteralPath (Join-Path $projectRoot $_) -Destination $stagingDirectory -Recurse
    }
    $setup = Join-Path $outputDirectory "AuraIsle-Setup-v$version-x64.exe"
    if (Test-Path -LiteralPath $setup) { Remove-Item -LiteralPath $setup -Force }
    & $NsisCompiler /V2 /WX "/DAPP_VERSION=$version" "/DPROJECT_DIR=$projectRoot" "/DSOURCE_EXE=$($stagingDirectory)\AuraIsle.exe" "/DAURA_EXE=$($stagingDirectory)\aura.exe" "/DOUTPUT_FILE=$setup" (Join-Path $projectRoot 'installer\setup.nsi')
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
