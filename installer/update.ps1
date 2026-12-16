param([Parameter(Mandatory=$true)][string]$WorkPath, [Parameter(Mandatory=$true)][string]$TargetExe, [int]$ParentProcessId, [switch]$NoRestart)
$ErrorActionPreference = 'Stop'
try { [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false) } catch { }
$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules')
$cacheAlias = [IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA 'Auralsle\Updates')).TrimEnd('\')
$workRoot = [IO.Path]::GetFullPath($WorkPath).TrimEnd('\')
$target = [IO.Path]::GetFullPath($TargetExe)
$targetDir = Split-Path $target -Parent
$stagedInWork = $null
$stagedAuraInWork = $null
$tempInTarget = $null
$auraTempInTarget = $null
$workChecked = $false
$replaced = $false
$auraReplaced = $false
$exited = $false

function Test-LinkedPath([string]$PathToCheck) {
    $ancestor = [IO.Path]::GetFullPath($PathToCheck)
    while ($ancestor) {
        if ((Test-Path -LiteralPath $ancestor) -and ((Get-Item -LiteralPath $ancestor -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) { return $true }
        $ancestor = Split-Path $ancestor -Parent
    }
    return $false
}

function Assert-PlainPath([string]$PathToCheck) {
    if (Test-LinkedPath $PathToCheck) { throw '更新目录不能包含目录链接。' }
}

function Resolve-UpdateRoot([string]$Directory) {
    $path = [IO.Path]::GetFullPath($Directory)
    if ($path.Length -gt [IO.Path]::GetPathRoot($path).Length) { $path = $path.TrimEnd('\') }
    if (-not (Test-LinkedPath $path)) { return $path }
    # Windows PowerShell 5.1 的 Resolve-Path 不会展开父目录联接，按目录句柄取得最终路径。
    try {
    if (-not ('AuralsleUpdatePath' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;
public static class AuralsleUpdatePath {
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    private static extern SafeFileHandle CreateFile(string path, uint access, uint share, IntPtr security,
        uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    private static extern uint GetFinalPathNameByHandle(SafeFileHandle handle, StringBuilder name, uint size, uint flags);
    public static string Directory(string path) {
        using (var file = CreateFile(path, 0, 7, IntPtr.Zero, 3, 0x02000000, IntPtr.Zero)) {
            if (file.IsInvalid) throw new Win32Exception();
            var name = new StringBuilder(32768);
            uint size = GetFinalPathNameByHandle(file, name, (uint)name.Capacity, 0);
            if (size == 0) throw new Win32Exception();
            if (size >= name.Capacity) throw new System.IO.PathTooLongException();
            string result = name.ToString();
            if (result.StartsWith(@"\\?\UNC\", StringComparison.OrdinalIgnoreCase)) return @"\\" + result.Substring(8);
            if (result.StartsWith(@"\\?\", StringComparison.Ordinal) && result.Length > 5 && result[5] == ':') return result.Substring(4);
            return result;
        }
    }
}
'@
    }
    return [AuralsleUpdatePath]::Directory($path)
    } catch {
        return $path
    }
}

function Get-Sha256Hex([string]$FilePath) {
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $stream = [IO.File]::OpenRead($FilePath)
        try {
            $hashBytes = $sha.ComputeHash($stream)
            return ([BitConverter]::ToString($hashBytes) -replace '-', '')
        } finally {
            $stream.Dispose()
        }
    } finally {
        $sha.Dispose()
    }
}

function Test-DirWritable([string]$dir) {
    $probe = Join-Path $dir ('.auraisle-write-' + [Guid]::NewGuid().ToString('N') + '.tmp')
    try {
        [IO.File]::WriteAllBytes($probe, [byte[]]@(0))
        Remove-Item -LiteralPath $probe -Force -ErrorAction SilentlyContinue
        return $true
    } catch {
        return $false
    }
}

try {
    # 仅解析系统配置根和当前程序所在目录；专用缓存内的目录与目标文件继续逐项检查。
    $cacheRoot = (Join-Path (Resolve-UpdateRoot $env:LOCALAPPDATA) 'Auralsle\Updates').TrimEnd('\')
    if ($workRoot.StartsWith($cacheAlias + '\', [StringComparison]::OrdinalIgnoreCase)) {
        $workRoot = Join-Path $cacheRoot $workRoot.Substring($cacheAlias.Length + 1)
    } elseif (-not $workRoot.StartsWith($cacheRoot + '\', [StringComparison]::OrdinalIgnoreCase)) {
        throw '更新缓存目录无效。'
    }
    Assert-PlainPath $workRoot
    $workChecked = $true
    if (-not (Test-Path -LiteralPath $workRoot -PathType Container)) { throw '更新缓存目录不存在。' }
    $targetDir = Resolve-UpdateRoot $targetDir
    $target = Join-Path $targetDir ([IO.Path]::GetFileName($target))
    $auraTarget = Join-Path $targetDir 'aura.exe'
    Assert-PlainPath $target
    Assert-PlainPath $auraTarget
    if (-not (Test-Path -LiteralPath $target -PathType Leaf)) { throw "找不到当前程序：$target" }

    $stagedInWork = Join-Path $workRoot 'staged.exe'
    $stagedAuraInWork = Join-Path $workRoot 'staged-aura.exe'
    $backup = Join-Path $workRoot 'previous.exe'
    $auraBackup = Join-Path $workRoot 'previous-aura.exe'
    $hasAura = $false

    $version = (Get-Content -LiteralPath (Join-Path $workRoot 'version.txt') -Raw).Trim()
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "更新版本号无效：$version" }

    $archive = Join-Path $workRoot 'update.zip'
    if (-not (Test-Path -LiteralPath $archive -PathType Leaf)) { throw '更新压缩包不存在。' }

    $expectedHash = (Get-Content -LiteralPath (Join-Path $workRoot 'hash.txt') -Raw).Trim()
    $actualHash = Get-Sha256Hex $archive
    if ($expectedHash -notmatch '^[a-fA-F0-9]{64}$' -or -not [string]::Equals($actualHash, $expectedHash, [StringComparison]::OrdinalIgnoreCase)) {
        throw '更新包 SHA256 校验失败。'
    }

    # 1) 在缓存目录中解压主程序（支持任意目录层级或根目录中的 AuraIsle.exe / auralsle.exe，不受目标目录权限限制）
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        # 拒绝路径穿越 / 绝对路径条目，避免解压写到目标目录之外。
        $badEntries = @($zip.Entries | Where-Object {
            $n = ($_.FullName -replace '\\', '/')
            $n.StartsWith('/') -or $n -match '^[A-Za-z]:' -or $n -match '(^|/)\.\.(/|$)'
        })
        if ($badEntries.Count -gt 0) {
            throw "更新包包含非法路径：$($badEntries[0].FullName)"
        }
        $entries = @($zip.Entries | Where-Object {
            $leaf = [IO.Path]::GetFileName($_.FullName.Replace('\', '/'))
            $_.Length -gt 0 -and $_.Length -le 200MB -and (
                [string]::Equals($leaf, 'AuraIsle.exe', [StringComparison]::OrdinalIgnoreCase) -or
                [string]::Equals($leaf, 'auralsle.exe', [StringComparison]::OrdinalIgnoreCase)
            )
        })
        if ($entries.Count -ne 1) {
            throw "更新包中未找到唯一的 AuraIsle.exe（匹配数量：$($entries.Count)）。"
        }
        if (Test-Path -LiteralPath $stagedInWork) { Remove-Item -LiteralPath $stagedInWork -Force }
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entries[0], $stagedInWork, $true)
        $auraEntries = @($zip.Entries | Where-Object {
            $leaf = [IO.Path]::GetFileName($_.FullName.Replace('\', '/'))
            $_.Length -gt 0 -and $_.Length -le 200MB -and
            [string]::Equals($leaf, 'aura.exe', [StringComparison]::OrdinalIgnoreCase)
        })
        if ($auraEntries.Count -gt 1) {
            throw "更新包中存在多个 aura.exe（匹配数量：$($auraEntries.Count)）。"
        }
        if ($auraEntries.Count -eq 1) {
            if (Test-Path -LiteralPath $stagedAuraInWork) { Remove-Item -LiteralPath $stagedAuraInWork -Force }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($auraEntries[0], $stagedAuraInWork, $true)
            $hasAura = $true
        }
    } finally {
        $zip.Dispose()
    }

    # 2) 校验版本号（兼容 FileVersion 与 ProductVersion，容忍 .0 后缀）
    $toVerify = @($stagedInWork)
    if ($hasAura) { $toVerify += $stagedAuraInWork }
    foreach ($candidateExe in $toVerify) {
        $verOk = $false
        $actualVer = ''
        for ($tryVer = 0; $tryVer -lt 6 -and -not $verOk; $tryVer++) {
            $vi = [Diagnostics.FileVersionInfo]::GetVersionInfo($candidateExe)
            $fv = if ($vi.FileVersion) { $vi.FileVersion.Trim() } else { '' }
            $pv = if ($vi.ProductVersion) { $vi.ProductVersion.Trim() } else { '' }
            $actualVer = if ($fv) { $fv } else { $pv }
            if ($fv -eq $version -or $fv -eq "$version.0" -or $pv -eq $version -or $pv -eq "$version.0") {
                $verOk = $true
            } else {
                Start-Sleep -Milliseconds 150
            }
        }
        if (-not $verOk -and $actualVer) {
            throw "安装包版本不匹配（期望 $version，实际 $actualVer）。"
        }
    }

    # 3) 预检查目标目录是否可写（若安装在 Program Files 等受保护目录，则后续提权替换）
    $needsElevation = -not (Test-DirWritable $targetDir)

    # 通知主程序准备完成，可以安全退出
    [IO.File]::WriteAllText((Join-Path $workRoot 'ready'), 'ok', [Text.UTF8Encoding]::new($false))

    if ($ParentProcessId -gt 0) {
        $parent = Get-Process -Id $ParentProcessId -ErrorAction SilentlyContinue
        if ($parent -and -not $parent.WaitForExit(60000)) { throw '灵屿 AuraIsle 尚未退出，请稍后重试。' }
    }
    $exited = $true
    # 先免 UAC 通知高权限 PawnIO 后台采集助手优雅退出并释放旧 exe 文件句柄
    foreach ($evName in @('Global\AuraIsle.PawnIoStop', 'Local\AuraIsle.PawnIoStop')) {
        try {
            $ev = [System.Threading.EventWaitHandle]::OpenExisting($evName)
            try { $ev.Set() | Out-Null } finally { $ev.Dispose() }
        } catch { }
    }
    # 留出短暂缓冲，等待 Windows / 杀毒软件与后台采集助手释放旧 exe 文件句柄
    Start-Sleep -Milliseconds 350

    if ($needsElevation) {
        $elevScript = Join-Path $workRoot 'elevated-replace.ps1'
        $auraSrcLit = if ($hasAura) { $stagedAuraInWork.Replace("'", "''") } else { '' }
        $auraDstLit = $auraTarget.Replace("'", "''")
        $elevBody = @"
`$ErrorActionPreference = 'Stop'
function Replace-FileAtomically([string]`$src, [string]`$dst) {
    `$dir = Split-Path `$dst -Parent
    `$tmp = Join-Path `$dir ('.auraisle-update-' + [Guid]::NewGuid().ToString('N') + '.tmp')
    try {
        [IO.File]::Copy(`$src, `$tmp, `$true)
        for (`$i = 0; `$i -lt 15; `$i++) {
            try {
                if (Test-Path -LiteralPath `$dst -PathType Leaf) {
                    [IO.File]::Replace(`$tmp, `$dst, [NullString]::Value)
                } else {
                    [IO.File]::Move(`$tmp, `$dst)
                }
                return
            } catch {
                Start-Sleep -Milliseconds 300
            }
        }
        throw "无法覆盖受保护目录中的程序文件：`$dst"
    } finally {
        if (Test-Path -LiteralPath `$tmp) { Remove-Item -LiteralPath `$tmp -Force -ErrorAction SilentlyContinue }
    }
}
Replace-FileAtomically '$($stagedInWork.Replace("'", "''"))' '$($target.Replace("'", "''"))'
if ('$auraSrcLit' -ne '') {
    Replace-FileAtomically '$auraSrcLit' '$auraDstLit'
}
exit 0
"@
        [IO.File]::WriteAllText($elevScript, $elevBody, [Text.UTF8Encoding]::new($true))
        $proc = Start-Process -FilePath (Join-Path $PSHOME 'powershell.exe') -Verb RunAs -PassThru -Wait -WindowStyle Hidden -ArgumentList @(
            '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', $elevScript
        )
        if (-not $proc -or $proc.ExitCode -ne 0) {
            throw '管理员提权覆盖失败或已取消。'
        }
        $replaced = $true
        if ($hasAura) { $auraReplaced = $true }
    } else {
        # 缓存可能启用 EFS；先在缓存中备份旧程序，再于目标目录内暂存并使用 File.Replace 原子替换。
        [IO.File]::Copy($target, $backup, $true)
        $tempInTarget = Join-Path $targetDir ('.auraisle-update-' + [Guid]::NewGuid().ToString('N') + '.tmp')
        [IO.File]::Copy($stagedInWork, $tempInTarget, $true)
        $copied = $false
        $lastErr = ''
        for ($attempt = 0; $attempt -lt 15 -and -not $copied; $attempt++) {
            try {
                [IO.File]::Replace($tempInTarget, $target, [NullString]::Value)
                $copied = $true
            } catch {
                $lastErr = $_.Exception.Message
                Start-Sleep -Milliseconds 300
            }
        }
        if (-not $copied) { throw "无法覆盖主程序：$lastErr" }
        $replaced = $true

        if ($hasAura) {
            $auraExisted = Test-Path -LiteralPath $auraTarget -PathType Leaf
            if ($auraExisted) { [IO.File]::Copy($auraTarget, $auraBackup, $true) }
            $auraTempInTarget = Join-Path $targetDir ('.auraisle-aura-update-' + [Guid]::NewGuid().ToString('N') + '.tmp')
            [IO.File]::Copy($stagedAuraInWork, $auraTempInTarget, $true)
            $auraCopied = $false
            $auraLastErr = ''
            for ($attempt = 0; $attempt -lt 15 -and -not $auraCopied; $attempt++) {
                try {
                    if ($auraExisted) {
                        [IO.File]::Replace($auraTempInTarget, $auraTarget, [NullString]::Value)
                    } else {
                        [IO.File]::Move($auraTempInTarget, $auraTarget)
                    }
                    $auraCopied = $true
                } catch {
                    $auraLastErr = $_.Exception.Message
                    Start-Sleep -Milliseconds 300
                }
            }
            if (-not $auraCopied) { throw "无法覆盖 aura.exe：$auraLastErr" }
            $auraReplaced = $true
        }
    }

    # 若已配置免管理员 PawnIO 后台采集计划任务，更新后自动静默拉起，避免重新授权
    try {
        $q = Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\schtasks.exe') -ArgumentList @('/Query', '/TN', 'AuraIsleSensorHelper') -WindowStyle Hidden -Wait -PassThru -ErrorAction SilentlyContinue
        if ($q -and $q.ExitCode -eq 0) {
            Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\schtasks.exe') -ArgumentList @('/Run', '/TN', 'AuraIsleSensorHelper') -WindowStyle Hidden -Wait -ErrorAction SilentlyContinue | Out-Null
        }
    } catch { }
    if (-not $NoRestart) { Start-Process -FilePath $target -WorkingDirectory $targetDir -WindowStyle Hidden }

    foreach ($key in @(
        'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\AuraIsle',
        'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Auralsle'
    )) {
        $registered = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
        $registeredDir = $null
        if ($registered -and $registered.InstallLocation) { try { $registeredDir = Resolve-UpdateRoot $registered.InstallLocation } catch { } }
        if ($registeredDir -and [string]::Equals($registeredDir, $targetDir, [StringComparison]::OrdinalIgnoreCase)) {
            Set-ItemProperty -LiteralPath $key -Name DisplayVersion -Value $version -ErrorAction SilentlyContinue
            # 只统计灵屿 AuraIsle 自己的文件，不把共享目录里的其他软件算进来。
            $own = @('AuraIsle.exe','aura.exe','auralsle.exe','Uninstall.exe','LICENSE','THIRD_PARTY_NOTICES.txt') | ForEach-Object { Join-Path $targetDir $_ } | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf }
            $sizeKb = [int][Math]::Ceiling((($own | ForEach-Object { (Get-Item -LiteralPath $_).Length }) | Measure-Object -Sum).Sum / 1KB)
            if ($sizeKb -gt 0) { Set-ItemProperty -LiteralPath $key -Name EstimatedSize -Value $sizeKb -Type DWord -ErrorAction SilentlyContinue }
        }
    }

    try { Remove-Item -LiteralPath $workRoot -Recurse -Force -ErrorAction SilentlyContinue } catch { }
} catch {
    $message = $_.Exception.Message
    if ($replaced -and (Test-Path -LiteralPath $backup)) {
        try { [IO.File]::Copy($backup, $target, $true) } catch { }
    }
    if ($auraReplaced) {
        if (Test-Path -LiteralPath $auraBackup) {
            try { [IO.File]::Copy($auraBackup, $auraTarget, $true) } catch { }
        } elseif (Test-Path -LiteralPath $auraTarget) {
            try { Remove-Item -LiteralPath $auraTarget -Force -ErrorAction SilentlyContinue } catch { }
        }
    }
    foreach ($tmpFile in @($tempInTarget, $auraTempInTarget, $stagedInWork, $stagedAuraInWork)) {
        if ($tmpFile -and (Test-Path -LiteralPath $tmpFile)) {
            Remove-Item -LiteralPath $tmpFile -Force -ErrorAction SilentlyContinue
        }
    }
    if (-not $exited -or $NoRestart) {
        if ($workChecked) {
            try {
                $errorPath = Join-Path $workRoot 'error.txt'
                Assert-PlainPath $errorPath
                [IO.File]::WriteAllText($errorPath, $message, [Text.UTF8Encoding]::new($false))
            } catch { }
            if ($NoRestart) {
                try {
                    $archive = Join-Path $workRoot 'update.zip'
                    Assert-PlainPath $archive
                    Remove-Item -LiteralPath $archive -Force -ErrorAction SilentlyContinue
                } catch { }
            }
        }
        exit 1
    }
    if ($exited) {
        Start-Process -FilePath $target -WorkingDirectory $targetDir -WindowStyle Hidden
    }
    try {
        Add-Type -AssemblyName System.Windows.Forms
        [System.Windows.Forms.MessageBox]::Show("更新未完成：$message`r`n原版本已保留，可稍后重试或通过浏览器下载。", '灵屿 AuraIsle 更新') | Out-Null
    } catch { }
    exit 1
}
