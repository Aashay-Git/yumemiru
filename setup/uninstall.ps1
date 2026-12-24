# Takes YumeMiru off this PC: its start with Windows, its shortcut in the Start menu, the program, and everything the setup fetched. Your names, history and
# settings only go if you say so. Files that aren't YumeMiru's stay where they are, whatever folder it was put in.
param([switch]$Yes, [switch]$KeepData)
$ErrorActionPreference = 'Stop'
$root = (Split-Path $PSScriptRoot -Parent).TrimEnd('\')
$exe = Join-Path $root 'YumeMiru.exe'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$approved = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'

function Test-Link($item) { [bool]($item.Attributes -band [IO.FileAttributes]::ReparsePoint) }

# A folder with all that's in it. A link only goes itself: what it leads to belongs to somebody else.
function Remove-Tree($path) {
    $i = Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
    if (-not $i) { return }
    if ($i.PSIsContainer -and -not (Test-Link $i)) {
        foreach ($c in Get-ChildItem -LiteralPath $path -Force) { Remove-Tree $c.FullName }
    }
    if ($i.PSIsContainer) { [IO.Directory]::Delete($i.FullName) } else { $i.Attributes = 'Normal'; [IO.File]::Delete($i.FullName) }
}

# Files in one folder that are called like this. The folder goes too when nothing else is in it.
function Remove-Named($folder, $names) {
    $i = Get-Item -LiteralPath $folder -Force -ErrorAction SilentlyContinue
    if (-not $i) { return }
    if (Test-Link $i) { return Remove-Tree $folder }
    foreach ($f in Get-ChildItem -LiteralPath $folder -Force -File) {
        if ($names.Where({ $f.Name -like $_ })) { Remove-Tree $f.FullName }
    }
    Remove-Empty $folder
}

# Files of the setup, by their paths in YumeMiru's folder, and the folders that are empty then. Where a folder on the way
# is a link, only the link goes.
function Remove-Known($files) {
    foreach ($f in $files) {
        $at = $root
        foreach ($n in $f -split '/') {
            $at = Join-Path $at $n
            $i = Get-Item -LiteralPath $at -Force -ErrorAction SilentlyContinue
            if (-not $i) { break }
            if (Test-Link $i) { Remove-Tree $at; break }
            if (-not $i.PSIsContainer) { Remove-Tree $at }
        }
        for ($d = Split-Path (Join-Path $root $f) -Parent; $d.Length -gt $root.Length; $d = Split-Path $d -Parent) { Remove-Empty $d }
    }
}

# Locale Emulator, as far as it's in YumeMiru's folder: what comes in its zip, and what it writes.
function Remove-LocaleEmulator {
    $top = Join-Path $root 'runtime\locale-emulator'
    $i = Get-Item -LiteralPath $top -Force -ErrorAction SilentlyContinue
    if (-not $i) { return }
    if (Test-Link $i) { return Remove-Tree $top }
    $in = @(Get-ChildItem -LiteralPath $top -Force -Directory | Where-Object { $_.Name -eq 'for-yumemiru' -or $_.Name -like 'Locale*Emulator*' } | ForEach-Object FullName)
    foreach ($d in $in + $top) {
        if (-not (Test-Link (Get-Item -LiteralPath $d -Force))) { Remove-Named (Join-Path $d 'Lang') '*.xaml', '*.xml' }
        Remove-Named $d 'LE*.exe', 'LE*.dll', 'LE*.xml', 'LoaderDll.dll', 'LocaleEmulator.dll', '*.installer.bak'
    }
}

function Remove-Empty($folder) {
    if ((Test-Path -LiteralPath $folder) -and -not (Get-ChildItem -LiteralPath $folder -Force)) { [IO.Directory]::Delete($folder) }
}

function Get-Running {
    Get-Process -Name 'YumeMiru', 'llama-server' -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith("$root\", 'OrdinalIgnoreCase') }
}

# The shortcut in the Start menu, if it leads to the YumeMiru in this folder.
function Remove-Shortcut($programs) {
    $link = Join-Path $programs 'YumeMiru.lnk'
    if (-not (Test-Path -LiteralPath $link)) { return }
    # Not with WScript.Shell, which can't read Japanese folder names on most PCs.
    $to = $null
    try { $to = (New-Object -ComObject Shell.Application).NameSpace($programs).ParseName('YumeMiru.lnk').GetLink.Path } catch {}
    if ($to -ne $exe) { return }
    [IO.File]::Delete($link)
    Write-Host "It's no longer in the Start menu."
}

# Asks it to quit, like its own menu does, so that everything is saved or, in incognito, deleted.
function Stop-YumeMiru {
    if (-not (Get-Running)) { return }
    Write-Host 'YumeMiru is open. Closing it...'
    Add-Type -Namespace Yume -Name Win -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string kind, string title);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr a, IntPtr b);
'@
    $ours = @(Get-Running | ForEach-Object Id)
    $w = [IntPtr]::Zero
    while (($w = [Yume.Win]::FindWindowEx([IntPtr]::Zero, $w, 'YumeMiruOverlay', [NullString]::Value)) -ne [IntPtr]::Zero) {
        $id = [uint32]0
        [void][Yume.Win]::GetWindowThreadProcessId($w, [ref]$id)
        if ($ours -contains $id) { [void][Yume.Win]::PostMessage($w, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
    }
    for ($n = 0; (Get-Running) -and $n -lt 40; $n++) { Start-Sleep -Milliseconds 500 }
    if (Get-Running) { throw "YumeMiru is still open. Right click the moon at the right end of the taskbar, choose Quit, and start this again." }
}

# Only the line that starts the YumeMiru in this folder. There may be another one.
function Remove-Startup {
    $line = (Get-ItemProperty -LiteralPath $run -ErrorAction SilentlyContinue).YumeMiru
    if (-not $line -or $line.IndexOf("`"$exe`"", [StringComparison]::OrdinalIgnoreCase) -lt 0) { return }
    Remove-ItemProperty -LiteralPath $run -Name 'YumeMiru'
    Remove-ItemProperty -LiteralPath $approved -Name 'YumeMiru' -ErrorAction SilentlyContinue
    Write-Host 'It no longer starts with Windows.'
}

try {
    Write-Host ''
    Write-Host 'Remove YumeMiru' -ForegroundColor Cyan
    Write-Host "Folder: $root"
    Write-Host ''
    $data = Join-Path $root 'data'
    $all = -not $KeepData
    if (-not $Yes) {
        Write-Host 'This removes YumeMiru, its engine and its translators from this PC. Your games stay as they are.'
        if (Test-Path -LiteralPath $data) {
            Write-Host 'What about your settings, names, history and saved translations?'
            Write-Host '  1  Delete them too'
            Write-Host '  2  Keep them, in the folder "data"'
        } else {
            Write-Host '  1  Remove it'
        }
        $a = (Read-Host 'Type the number, or press Enter to leave everything as it is').Trim()
        if ($a -notin '1', '2') { Write-Host 'Nothing was removed.'; exit 2 }
        $all = $a -eq '1'
    }
    Stop-YumeMiru
    Remove-Startup
    Remove-Shortcut ([Environment]::GetFolderPath('Programs'))
    if (Test-Path -LiteralPath (Join-Path $root 'Cargo.toml')) {
        throw "This folder also holds YumeMiru's source code, so nothing in it was deleted. You can delete the folder yourself."
    }
    $parts = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'parts.json') -Raw | ConvertFrom-Json
    # The largest first: if something is in the way, that's noticed before the small things are gone.
    foreach ($p in $parts | Sort-Object { -$_.size }) {
        if ($p.file) { Remove-Known $p.file; continue }
        # The folder of the archive, or of the one file that was taken out of it.
        $in = if ($p.files) { $p.unpack.'*' } else { (Split-Path $p.needs[0] -Parent) -replace '\\', '/' }
        $all_in = if ($p.files) { $p.files | ForEach-Object { "$in/$_" } } else { $p.needs }
        Remove-Known (@($all_in) + "$in/part.txt")
    }
    Remove-LocaleEmulator
    Remove-Empty (Join-Path $root 'runtime')
    $fetched = $parts | ForEach-Object { $n = $_.id + [IO.Path]::GetExtension(([uri]$_.url).AbsolutePath); $n; "$n.part" }
    Remove-Named (Join-Path $root 'setup-downloads') (@($fetched) + 'vc_redist.x64.exe')
    if ($all) {
        Remove-Named (Join-Path $data 'games') '*.sqlite', '*.sqlite-*', '*.sqlite.*', '*.names.*', '*.about.*', '*.cover', '*.cover.*', '*.history.txt', '*.new'
        Remove-Named (Join-Path $data 'journal') '*.records', '*.jsonl', '*.new'
        Remove-Named $data 'settings*.toml', 'settings.new', 'key*.bin', 'key.new', 'private*.bin', 'private.new', 'log.txt', 'log.old.txt', 'engine-*.log', 'can-write', 'scaling-told'
    }
    Remove-Named (Join-Path $root 'licences') 'Apache-2.0.txt', 'rust-crates.txt'
    Remove-Named "$root\" 'YumeMiru.exe', 'Read me.txt', 'LICENSE', 'THIRD_PARTY.md', 'Setup.cmd'
    Remove-Named $PSScriptRoot 'setup.ps1', 'parts.json', 'uninstall.ps1'
    Write-Host ''
    Write-Host 'YumeMiru is removed.' -ForegroundColor Green
    $left = @(Get-ChildItem -LiteralPath "$root\" -Force | Where-Object Name -ne 'Uninstall.cmd')
    if ($left) {
        Write-Host "Still in ${root}: $(($left | ForEach-Object Name) -join ', ')"
        if (-not $all -and (Test-Path -LiteralPath $data)) { Write-Host 'If you install YumeMiru there again, it finds your names and settings in "data".' }
    }
    Write-Host "Microsoft's Visual C++ Runtime stays, because other programs use it too."
} catch {
    Write-Host ''
    Write-Host $_.Exception.Message -ForegroundColor Red
    exit 1
}
