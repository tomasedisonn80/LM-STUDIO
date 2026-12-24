# Copyright (C) 2026 Lemon Studio contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# Installs, runs, updates and uninstalls Lemon Studio's .msi as a user would, and checks what each step leaves
# (docs/installers.md). For a throwaway machine (CI): it installs into the real per-user folders and refuses where Lemon
# Studio is installed already.
#
#   test.ps1 -Msi <LemonStudio.msi> -Newer <a newer one> [-Plugins <paths, ';' between>] [-Shots <folder>]
#
# Plugins: files the installed copy has to load, a 32-bit one say. Shots: where pictures of the windows go.
param([Parameter(Mandatory)][string]$Msi, [Parameter(Mandatory)][string]$Newer, [string]$Plugins = "", [string]$Shots = "")
$ErrorActionPreference = "Stop"
$script:fails = 0
function Check($what, $ok) {
    if ($ok) { Write-Host "ok    $what" } else { Write-Host "FAIL  $what"; $script:fails++ }
}
function Value($key, $name = "") {
    $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($key)
    if ($null -eq $k) { return $null }
    try { return $k.GetValue($name) } finally { $k.Close() }
}
function Put($key, $name, $value) {
    $k = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($key)
    $k.SetValue($name, $value); $k.Close()
}
function Msiexec($what, [string[]]$arguments) {
    $log = Join-Path $env:TEMP "lemon-msi.log"
    $p = Start-Process msiexec -ArgumentList ($arguments + @("/qn", "/norestart", "/l*v", "`"$log`"")) -PassThru -Wait
    if ($p.ExitCode -ne 0) { Get-Content $log -Tail 60 | Write-Host }
    Check "$what (msiexec: $($p.ExitCode))" ($p.ExitCode -eq 0)
}
# A window program: PowerShell waits for it, and sees its output, only this way.
function Run($arguments) {
    $out = Join-Path $env:TEMP "lemon-out.txt"
    $p = Start-Process $program -ArgumentList $arguments -PassThru -Wait -RedirectStandardOutput $out
    Get-Content $out | Write-Host
    return @{ Code = $p.ExitCode; Text = (Get-Content $out -Raw) }
}
function Shot($name) {
    if (-not $Shots) { return }
    try {
        Add-Type -AssemblyName System.Windows.Forms, System.Drawing
        $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
        $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
        [System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
        New-Item -ItemType Directory -Force $Shots | Out-Null
        $i.Save((Join-Path (Resolve-Path $Shots) "$name.png"))
    } catch { Write-Host "no picture of ${name}: $_" }
}
# Its entries in Add and Remove Programs, which lists all of these places. Windows Installer picks the place: the
# user's own, or the machine's where the installer runs with an administrator's full rights, as it does on CI.
function Uninstall-Entry {
    foreach ($root in "HKCU:\Software", "HKLM:\Software", "HKLM:\Software\WOW6432Node") {
        foreach ($k in Get-ChildItem "$root\Microsoft\Windows\CurrentVersion\Uninstall" -ErrorAction SilentlyContinue) {
            if ($k.GetValue("DisplayName") -eq "Lemon Studio" -and $k.GetValue("SystemComponent") -ne 1) {
                Write-Host "      listed in $($k.Name), version $($k.GetValue('DisplayVersion'))"
                $k.Name
            }
        }
    }
}

$Msi = (Resolve-Path $Msi).Path
$Newer = (Resolve-Path $Newer).Path
$folder = Join-Path $env:LOCALAPPDATA "Programs\Lemon Studio"
$program = Join-Path $folder "LemonStudio.exe"
$start = Join-Path ([Environment]::GetFolderPath("Programs")) "Lemon Studio.lnk"
$desktop = Join-Path ([Environment]::GetFolderPath("DesktopDirectory")) "Lemon Studio.lnk"
$clap = Join-Path $env:LOCALAPPDATA "Programs\Common\CLAP"
$vst3 = Join-Path $env:LOCALAPPDATA "Programs\Common\VST3"
$record = "Software\Lemon Studio\Install\Stable"
if (Test-Path $folder) { throw "Lemon Studio is installed here already: this test would remove it" }

Write-Host "== The installer's window"
$p = Start-Process msiexec -ArgumentList "/i", "`"$Msi`"" -PassThru
Start-Sleep 8
Shot "installer"
Check "it opens and waits" (-not $p.HasExited)
Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
Start-Sleep 2

Write-Host "== A first install, where another program opens .flp files"
Put "Software\Classes\.flp" "" "Other.flp.1"
Msiexec "installed" @("/i", "`"$Msi`"")
Check "the program is there" (Test-Path $program)
Check "the Start menu shortcut is there" (Test-Path $start)
Check "the desktop shortcut is there" (Test-Path $desktop)
Check "the plugins are there" ((@(Get-ChildItem $clap -Filter *.clap).Count -gt 20) -and (@(Get-ChildItem $vst3 -Filter *.vst3).Count -gt 20))
Check "the record says where" ((Value $record "Path").TrimEnd("\") -eq $folder)
Check "Add and Remove Programs lists it" ($null -ne (Uninstall-Entry))
Check ".lemon files open with it" ((Value "Software\Classes\.lemon") -eq "LemonStudio.Project")
Check "with this program" ((Value "Software\Classes\LemonStudio.Project\shell\open\command") -eq "`"$program`" `"%1`"")
Check ".flp files still open with the other program" ((Value "Software\Classes\.flp") -eq "Other.flp.1")
Check "and offer Lemon Studio" ($null -ne (Value "Software\Classes\.flp\OpenWithProgids" "LemonStudio.Project"))

Write-Host "== The installed program"
# The names of the runtime DLLs a clean Windows lacks; the 32-bit bridge and the updater inside it are read too.
$bytes = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($program))
foreach ($dll in "VCRUNTIME140", "MSVCP140") {
    Check "it needs no $dll.dll" ($bytes.IndexOf("$dll.dll", [StringComparison]::OrdinalIgnoreCase) -lt 0)
}
$bytes = $null
$env:OPENSTUDIO_USER_DIR = Join-Path $env:TEMP "lemon-installer-test"
$v = Run @("--version")
Check "it says its version" ($v.Code -eq 0 -and $v.Text -like "Lemon Studio *")
$check = @("--check-install", "--online", "`"$(Join-Path $clap 'Lemon Reverb.clap')`"")
foreach ($f in $Plugins.Split(";") | Where-Object { $_ }) { $check += "`"$f`"" }
Check "it has all its parts" ((Run $check).Code -eq 0)
$p = Start-Process $program -PassThru
$titled = $false
for ($i = 0; $i -lt 60 -and -not $titled; $i++) { Start-Sleep 1; $p.Refresh(); $titled = -not $p.HasExited -and $p.MainWindowTitle -like "*Lemon Studio*" }
Start-Sleep 5
Shot "program"
Check "its window opens" $titled
Check "it goes on running" (-not $p.HasExited)
if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() }

Write-Host "== A newer version over it, once the desktop shortcut was deleted"
$made = (Get-Item $start).CreationTimeUtc
Remove-Item $desktop
Msiexec "updated" @("/i", "`"$Newer`"")
Check "one entry in Add and Remove Programs" (@(Uninstall-Entry).Count -eq 1)
Check "the program is there" (Test-Path $program)
Check "the Start menu shortcut is the same one" ((Test-Path $start) -and (Get-Item $start).CreationTimeUtc -eq $made)
Check "the desktop shortcut stays deleted" (-not (Test-Path $desktop))
Check "the plugins are there" (@(Get-ChildItem $clap -Filter *.clap).Count -gt 20)
Check ".lemon files open with it" ((Value "Software\Classes\.lemon") -eq "LemonStudio.Project")

Write-Host "== Uninstalled, after .flp files were given to Lemon Studio in its settings"
Put "Software\Classes\LemonStudio.Project" "Previous" "Other.flp.1"
Put "Software\Classes\.flp" "" "LemonStudio.Project"
Msiexec "uninstalled" @("/x", "`"$Newer`"")
Check "Add and Remove Programs lists it no more" (@(Uninstall-Entry).Count -eq 0)
Check "the program's folder is gone" (-not (Test-Path $folder))
Check "the Start menu shortcut is gone" (-not (Test-Path $start))
Check "the plugins are gone" (@(Get-ChildItem $clap, $vst3 -ErrorAction SilentlyContinue).Count -eq 0)
Check "the record is gone" ($null -eq (Value $record "Path"))
Check ".flp files open with the other program again" ((Value "Software\Classes\.flp") -eq "Other.flp.1")
Check ".lemon files open with nothing" ($null -eq (Value "Software\Classes\.lemon"))
Check "its file type is gone" ($null -eq (Value "Software\Classes\LemonStudio.Project"))
Check "the user folder is kept" (Test-Path $env:OPENSTUDIO_USER_DIR)

Write-Host "== Installed without the plugins and the desktop shortcut"
Msiexec "installed" @("/i", "`"$Msi`"", "INSTALLPLUGINS=0", "DESKTOPSHORTCUT=0")
Msiexec "updated" @("/i", "`"$Newer`"")
Check "no plugins" (@(Get-ChildItem $clap, $vst3 -ErrorAction SilentlyContinue).Count -eq 0)
Check "no desktop shortcut" (-not (Test-Path $desktop))
Msiexec "uninstalled" @("/x", "`"$Newer`"")
Check "Add and Remove Programs lists it no more" (@(Uninstall-Entry).Count -eq 0)
Check "the program's folder is gone" (-not (Test-Path $folder))

if ($script:fails) { Write-Host "$script:fails failed"; exit 1 }
Write-Host "all passed"
exit 0
