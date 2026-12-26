# Read-only. Taskband is the order of the current user's taskbar, not the Start menu.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$folder = Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband'
$links = @(Get-ChildItem -LiteralPath $folder -File -Filter '*.lnk' -Force -ErrorAction SilentlyContinue)
$binary = (Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue).Favorites
$records = @()
if ($binary) {
    $pos = 0
    while ($pos -lt $binary.Length -and $binary[$pos] -ne 255) {
        if ($pos + 5 -gt $binary.Length) { throw 'Truncated Taskband record' }
        $length = [BitConverter]::ToUInt32($binary,$pos+1)
        $pos += 5
        if ($length -lt 2 -or $length -gt ($binary.Length-$pos)) { throw 'Unknown Taskband format' }
        # ITEMIDLIST fields can start on either byte alignment.
        $text = [Text.Encoding]::Unicode.GetString($binary,$pos,$length)
        $text += [char]0
        $text += [Text.Encoding]::Unicode.GetString($binary,$pos+1,($length-1))
        $records += $text
        $pos += $length
    }
} else {
    $records = @($links | Sort-Object CreationTime | ForEach-Object { $_.Name })
}
$ws = New-Object -ComObject WScript.Shell
$packages = $null
$pins = @()
foreach ($record in $records) {
    $path = $null
    $launch = $null
    if ($record.Contains('Microsoft.Windows.Explorer')) {
        $path = Join-Path $env:WINDIR 'explorer.exe'
        $launch = $path
    } else {
        $link = $links | Where-Object { $record.IndexOf($_.Name,[StringComparison]::OrdinalIgnoreCase) -ge 0 } | Sort-Object { $_.Name.Length } -Descending | Select-Object -First 1
        if ($link) {
            $launch = $link.FullName
            try { $path = $ws.CreateShortcut($launch).TargetPath } catch { $path = $null }
            if (!$path -or !($path.EndsWith('.exe',[StringComparison]::OrdinalIgnoreCase))) { $path = $launch }
        } elseif ($record.Contains('!')) {
            if ($null -eq $packages) { $packages = @(Get-AppxPackage -ErrorAction SilentlyContinue) }
            foreach ($package in $packages) {
                if (!$record.Contains($package.PackageFamilyName + '!')) { continue }
                try { $manifest = Get-AppxPackageManifest -Package $package.PackageFullName } catch { continue }
                foreach ($application in $manifest.Package.Applications.Application) {
                    $id = $package.PackageFamilyName + '!' + $application.Id
                    if ($record.IndexOf(($id + [char]0),[StringComparison]::OrdinalIgnoreCase) -lt 0) { continue }
                    $launch = 'shell:AppsFolder\' + $id
                    $path = $launch
                    if ($application.Executable -and $package.InstallLocation) {
                        $target = Join-Path $package.InstallLocation $application.Executable
                        if (Test-Path -LiteralPath $target -PathType Leaf) { $path = $target }
                    }
                    break
                }
                if ($launch) { break }
            }
        }
    }
    if ($path -and $launch) { $pins += [PSCustomObject]@{path=$path; launch=$launch} }
}
ConvertTo-Json -Compress -Depth 3 -InputObject @{pins=$pins;total=$records.Count}
