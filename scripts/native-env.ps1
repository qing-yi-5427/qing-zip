# Invoke in the build process only. The Windows SDK may live outside Program Files.
if (!$env:GPUI_FXC_PATH) {
    $root = (Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots' -Name KitsRoot10 -ErrorAction SilentlyContinue).KitsRoot10
    if ($root) {
        $fxc = Get-ChildItem -Path (Join-Path $root 'bin\*\x64\fxc.exe') -File -ErrorAction SilentlyContinue |
            Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
        if ($fxc) {
            $env:GPUI_FXC_PATH = $fxc.FullName
            $env:Path = $fxc.DirectoryName + ';' + $env:Path
        }
    }
}
