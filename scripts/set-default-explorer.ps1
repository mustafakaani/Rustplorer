# Registers Rustplorer.exe via native COM DelegateExecute (IExecuteCommand LocalServer32)
# for folders, Jump List verbs, pinned Taskbar Explorer icon, and Win+E,
# migrates Windows Explorer's Quick Access pinned folders into Rustplorer,
# and hands off any open Windows Explorer window straight into Rustplorer in the same folder.

$clsid = "{8A4E6F10-7C2B-4F31-9B45-2E8C7D1A90F3}"
$exePath = Join-Path $PSScriptRoot "..\Rustplorer.exe"
if (-not (Test-Path $exePath)) {
    Write-Error "Rustplorer.exe not found at: $exePath"
    exit 1
}
$srcExe = (Resolve-Path $exePath).Path
$batDir = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path

# Stop any running Rustplorer instance before installing/updating the self-contained copy.
& $srcExe --quit 2>$null | Out-Null
for ($i = 0; $i -lt 15; $i++) {
    if (-not (Get-Process Rustplorer -ErrorAction SilentlyContinue)) { break }
    Start-Sleep -Milliseconds 100
}
Get-Process -Name Rustplorer -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 200

# Install Rustplorer.exe into %LOCALAPPDATA%\Rustplorer\app so users can safely delete the ZIP & extracted folder.
$installDir = Join-Path $env:LOCALAPPDATA "Rustplorer\app"
New-Item -ItemType Directory -Force -Path $installDir | Out-Null
$exe = Join-Path $installDir "Rustplorer.exe"
if (-not $srcExe.Equals($exe, [System.StringComparison]::OrdinalIgnoreCase)) {
    Copy-Item -Path $srcExe -Destination $exe -Force
    Write-Output "Installed: $exe"
}
$cmd = "`"$exe`" `"%1`""

# 1. Detect & close any open stock Windows Explorer window (preferring the folder containing this script).
$openDir = ""
try {
    $shell = New-Object -ComObject Shell.Application
    $matchedWin = $null
    $fallbackWin = $null
    $fallbackDir = ""
    foreach ($w in @($shell.Windows())) {
        try {
            if ($w.FullName -and ($w.FullName -like "*explorer.exe")) {
                $p = ""
                try { $p = $w.Document.Folder.Self.Path } catch {}
                if ($p) {
                    if ($p.TrimEnd('\').Equals($batDir.TrimEnd('\'), [System.StringComparison]::OrdinalIgnoreCase)) {
                        $matchedWin = $w
                        $openDir = $p
                        break
                    }
                    $fallbackWin = $w
                    $fallbackDir = $p
                }
            }
        } catch {}
    }
    $targetWin = if ($matchedWin) { $matchedWin } else { $fallbackWin }
    if ($targetWin) {
        if (-not $openDir) { $openDir = $fallbackDir }
        try { $targetWin.Quit() } catch {}
    }
} catch {}

# 2. Register COM DelegateExecute handler for folders, Jump Lists, Taskbar icon, and Win+E (HKCU only).
$clsidKey = "HKCU:\Software\Classes\CLSID\$clsid\LocalServer32"
New-Item -Path $clsidKey -Force | Out-Null
Set-ItemProperty -Path $clsidKey -Name "(Default)" -Value "`"$exe`" --com-server"

foreach ($root in @(
    "HKCU:\Software\Classes\Folder\shell\open\command",
    "HKCU:\Software\Classes\Folder\shell\explore\command",
    "HKCU:\Software\Classes\Folder\shell\opennewwindow\command",
    "HKCU:\Software\Classes\Folder\shell\opennewtab\command",
    "HKCU:\Software\Classes\Folder\shell\opennewprocess\command",
    "HKCU:\Software\Classes\Directory\shell\open\command",
    "HKCU:\Software\Classes\Directory\shell\opennewwindow\command"
)) {
    New-Item -Path $root -Force | Out-Null
    Set-ItemProperty -Path $root -Name "(Default)" -Value $cmd
    Set-ItemProperty -Path $root -Name "DelegateExecute" -Value $clsid
    Write-Output "Registered: $root -> DelegateExecute $clsid"
}

$explorerClsid = "{52205fd8-5dfb-447d-801a-d0b52f2e83e1}"
foreach ($root in @(
    "HKCU:\Software\Classes\CLSID\$explorerClsid\shell\opennewwindow\command",
    "HKCU:\Software\Classes\CLSID\$explorerClsid\shell\open\command"
)) {
    New-Item -Path $root -Force | Out-Null
    Set-ItemProperty -Path $root -Name "(Default)" -Value "`"$exe`""
    Set-ItemProperty -Path $root -Name "DelegateExecute" -Value $clsid
    Write-Output "Registered: $root -> DelegateExecute $clsid"
}

$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
New-Item -Path $runKey -Force | Out-Null
Set-ItemProperty -Path $runKey -Name "Rustplorer" -Value "`"$exe`" --background"

# 3. Migrate all user-pinned Quick Access folders from Windows File Explorer into Rustplorer.
try {
    $shell = New-Object -ComObject Shell.Application
    $qa = $shell.Namespace('shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}')
    if ($qa) {
        $seen = @{}
        $paths = New-Object System.Collections.Generic.List[string]
        foreach ($it in $qa.Items()) {
            if ($it.IsFolder -and $it.Path -and (Test-Path -LiteralPath $it.Path -PathType Container)) {
                $key = $it.Path.ToLowerInvariant()
                if (-not $seen.ContainsKey($key)) {
                    $seen[$key] = $true
                    $paths.Add($it.Path)
                }
            }
        }
        if ($paths.Count -gt 0) {
            $dataDir = Join-Path $env:LOCALAPPDATA "Rustplorer"
            New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
            $qaFile = Join-Path $dataDir "quick_access.txt"
            $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
            [System.IO.File]::WriteAllLines($qaFile, $paths, $utf8NoBom)
            Write-Output "Migrated $($paths.Count) Quick Access pinned folders -> $qaFile"
        }
    }
} catch {
    Write-Warning "Quick Access migration skipped: $_"
}

try {
    Add-Type -Namespace Win32 -Name ShellNotify -MemberDefinition @"
[System.Runtime.InteropServices.DllImport("shell32.dll")]
public static extern void SHChangeNotify(int wEventId, int uFlags, System.IntPtr dwItem1, System.IntPtr dwItem2);
"@ -ErrorAction SilentlyContinue
    [Win32.ShellNotify]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)
} catch {}

# 4. Launch installed Rustplorer so it adopts Microsoft.Windows.Explorer AppUserModelID immediately.
if ($openDir) {
    Start-Process -FilePath $exe -ArgumentList "`"$openDir`""
} else {
    Start-Process -FilePath $exe -ArgumentList "--background"
}

Write-Output "Done! Rustplorer DelegateExecute COM handler is active."
