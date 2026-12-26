# Makes Prism Files open folders and drives for this user.
# Run with -Undo to put back what was there before.
param([switch]$Undo)
$ErrorActionPreference = 'Stop'
$exe = Join-Path $PSScriptRoot 'target\release\prism.exe'
$backup = Join-Path $PSScriptRoot 'folder-handler-backup'
$classes = 'Folder', 'Directory', 'Drive'
$hkcu = [Microsoft.Win32.Registry]::CurrentUser

function Test-Key($name) { $key = $hkcu.OpenSubKey($name); if ($key) { $key.Close(); $true } else { $false } }

if ($Undo) {
    if (-not (Test-Path (Join-Path $backup 'saved.txt'))) { throw "No saved setting in $backup" }
    foreach ($class in $classes) {
        # Take out only what this script added, so other programs' entries stay.
        $shell = $hkcu.OpenSubKey("Software\Classes\$class\shell", $true)
        if ($shell) {
            $command = $shell.OpenSubKey('open\command')
            $ours = $command -and "$($command.GetValue(''))" -like '*prism.exe" --files*'
            if ($command) { $command.Close() }
            if ($ours) {
                $shell.DeleteSubKeyTree('open', $false)
                if ($shell.GetValue('') -eq 'open') { $shell.DeleteValue('') }
            }
            $shell.Close()
        }
        $file = Join-Path $backup "$class.reg"
        if (Test-Path $file) { cmd /c "reg import `"$file`" >nul 2>&1"; if ($LASTEXITCODE) { throw "Could not restore $class" } }
    }
    'Put back the saved setting.'
}
else {
    if (-not (Test-Path $exe)) { throw "Prism is not built: $exe" }
    # Keep the first saved copy: a second run must not replace it with Prism's own entry.
    if (-not (Test-Path (Join-Path $backup 'saved.txt'))) {
        New-Item -ItemType Directory -Force $backup | Out-Null
        foreach ($class in $classes) {
            if (Test-Key "Software\Classes\$class\shell") {
                reg export "HKCU\Software\Classes\$class\shell" (Join-Path $backup "$class.reg") /y | Out-Null
                if ($LASTEXITCODE) { throw "Could not save $class" }
            }
        }
        Set-Content (Join-Path $backup 'saved.txt') (Get-Date -Format s)
    }
    foreach ($class in 'Directory', 'Drive') {
        $shell = $hkcu.CreateSubKey("Software\Classes\$class\shell")
        $shell.SetValue('', 'open')
        $command = $shell.CreateSubKey('open\command')
        $command.SetValue('', "`"$exe`" --files `"%1`"")
        $command.SetValue('DelegateExecute', '')
        $command.Close(); $shell.Close()
    }
    # "Folder" also covers This PC, the Recycle Bin and Control Panel, which
    # Prism Files cannot show, so those go back to Windows.
    $hkcu.DeleteSubKeyTree('Software\Classes\Folder\shell\open', $false)
    'Prism Files now opens folders and drives.'
}

Add-Type -Namespace Prism -Name Shell -MemberDefinition '[DllImport("shell32.dll")] public static extern void SHChangeNotify(int e, uint f, IntPtr a, IntPtr b);'
[Prism.Shell]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
foreach ($class in $classes) {
    $key = $hkcu.OpenSubKey("Software\Classes\$class\shell\open\command")
    "  ${class}: $(if ($key) { $key.GetValue(''); $key.Close() } else { 'Windows default' })"
}
