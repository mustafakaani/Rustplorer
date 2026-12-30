# Restores the default Windows 11 File Explorer for opening folders, Jump Lists, Taskbar icon, and Win+E (HKCU only),
# and reopens stock Windows Explorer in the same folder if Rustplorer was visibly open.

$clsid = "{8A4E6F10-7C2B-4F31-9B45-2E8C7D1A90F3}"
$exePath = Join-Path $PSScriptRoot "..\Rustplorer.exe"
$lastFile = Join-Path $env:LOCALAPPDATA "Rustplorer\last_visible_dir.txt"

# 1. Quit Rustplorer first so it writes its currently visible folder (if any) to last_visible_dir.txt.
if (Test-Path $exePath) {
    $exe = (Resolve-Path $exePath).Path
    & $exe --quit 2>$null | Out-Null
    for ($i = 0; $i -lt 15; $i++) {
        if (-not (Get-Process Rustplorer -ErrorAction SilentlyContinue)) { break }
        Start-Sleep -Milliseconds 100
    }
}

# 2. Remove all HKCU registrations.
$failed = $false
foreach ($regPath in @(
    "HKCU\Software\Classes\Folder\shell\open",
    "HKCU\Software\Classes\Folder\shell\explore",
    "HKCU\Software\Classes\Folder\shell\opennewwindow",
    "HKCU\Software\Classes\Folder\shell\opennewtab",
    "HKCU\Software\Classes\Folder\shell\opennewprocess",
    "HKCU\Software\Classes\Directory\shell\open",
    "HKCU\Software\Classes\Directory\shell\opennewwindow",
    "HKCU\Software\Classes\CLSID\$clsid",
    "HKCU\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}"
)) {
    $psPath = $regPath -replace '^HKCU\\', 'HKCU:\'
    if (Test-Path $psPath) {
        & reg.exe delete $regPath /f 2>$null | Out-Null
        if (Test-Path $psPath) {
            Remove-Item -Path $psPath -Recurse -Force -ErrorAction SilentlyContinue
        }
        if (Test-Path $psPath) {
            Write-Error "Failed to remove: $regPath"
            $failed = $true
        } else {
            Write-Output "Removed: $regPath"
        }
    }
}

$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
if (Get-ItemProperty -Path $runKey -Name "Rustplorer" -ErrorAction SilentlyContinue) {
    Remove-ItemProperty -Path $runKey -Name "Rustplorer" -ErrorAction SilentlyContinue
    Write-Output "Removed autostart: $runKey\Rustplorer"
}

foreach ($shellSub in @("HKCU:\Software\Classes\Folder\shell", "HKCU:\Software\Classes\Directory\shell")) {
    if (Test-Path $shellSub) {
        $subKeys = @(Get-ChildItem -Path $shellSub -ErrorAction SilentlyContinue)
        $item = Get-Item -Path $shellSub -ErrorAction SilentlyContinue
        $valCount = if ($item) { $item.Property.Count } else { 0 }
        if ($subKeys.Count -eq 0 -and $valCount -eq 0) {
            Remove-Item -Path $shellSub -Force -ErrorAction SilentlyContinue
        }
    }
}

try {
    Add-Type -Namespace Win32 -Name ShellNotify -MemberDefinition @"
[System.Runtime.InteropServices.DllImport("shell32.dll")]
public static extern void SHChangeNotify(int wEventId, int uFlags, System.IntPtr dwItem1, System.IntPtr dwItem2);
"@ -ErrorAction SilentlyContinue
    [Win32.ShellNotify]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)
} catch {}

# 3. Reopen stock Windows 11 File Explorer in the exact same folder if Rustplorer was visibly open.
if (Test-Path $lastFile) {
    $restoreDir = (Get-Content -Raw -Path $lastFile -Encoding UTF8 -ErrorAction SilentlyContinue)
    Remove-Item -Path $lastFile -Force -ErrorAction SilentlyContinue
    if ($restoreDir) {
        $restoreDir = $restoreDir.Trim().TrimStart([char]0xFEFF)
        if ($restoreDir) {
            Start-Process -FilePath "explorer.exe" -ArgumentList "`"$restoreDir`""
        }
    }
}

if ($failed) {
    exit 1
}
Write-Output "Done! Default Windows 11 File Explorer has been restored."
