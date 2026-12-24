# Fetches the engine, the text readers and a translator for YumeMiru, checks every file, and puts it in its place.
# What is fetched, and from where, is listed in parts.json. YumeMiru itself never goes online.
param(
    # Which translator: best, light, both or none. Asks when it isn't given.
    [ValidateSet('best', 'light', 'both', 'none')][string]$Translator,
    # Only look: check every file that is there against its checksum, and fetch nothing.
    [switch]$Check,
    # A folder with files that were fetched already, for example on another PC.
    [string]$From
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = Split-Path $PSScriptRoot -Parent
$parts = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'parts.json') -Raw | ConvertFrom-Json
# A name of its own: somebody may unpack YumeMiru right beside their own "Downloads".
$downloads = Join-Path $root 'setup-downloads'
# Setup.cmd passes on a path that ends with a backslash and a quote with that quote in it.
if ($From) { $From = $From.Trim('"') }
# The newest one, straight from Microsoft. It changes now and then, so its signature is checked instead of a checksum.
$runtime = 'https://aka.ms/vc14/vc_redist.x64.exe'

function Get-Size($bytes) {
    if ($bytes -ge 1e9) { '{0:0.0} GB' -f ($bytes / 1e9) } else { '{0:0} MB' -f [Math]::Max(1, $bytes / 1e6) }
}

function Test-Sum($path, $part) {
    (Get-Item -LiteralPath $path).Length -eq $part.size -and (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -eq $part.sha256
}

# All files that come out of an archive.
function Get-Unpacked($part) {
    if ($part.files) { $part.files | ForEach-Object { $part.unpack.'*' + '/' + $_ } } else { $part.needs }
}

# Where a file is. Translators may also lie in a folder inside "models".
function Find-Part($part) {
    if ($part.unpack) {
        foreach ($n in Get-Unpacked $part) { if (-not (Test-Path -LiteralPath (Join-Path $root $n))) { return $null } }
        return Join-Path $root $part.needs[0]
    }
    $p = Join-Path $root $part.file
    if (Test-Path -LiteralPath $p) { return $p }
    $models = Join-Path $root 'models'
    if ($part.file -like 'models/*' -and (Test-Path -LiteralPath $models)) {
        $f = Get-ChildItem -LiteralPath $models -Recurse -File -Filter (Split-Path $part.file -Leaf) | Select-Object -First 1
        if ($f) { return $f.FullName }
    }
    return $null
}

# Beside the files of an unpacked part stands the checksum of the archive they came from. It's written last and deleted
# first, so a part that was only half unpacked, or that belongs to an older YumeMiru, is fetched again.
function Get-Mark($part) {
    Join-Path (Split-Path (Join-Path $root $part.needs[0]) -Parent) 'part.txt'
}

function Read-Mark($part) {
    $m = Get-Mark $part
    if (Test-Path -LiteralPath $m) { "$(Get-Content -LiteralPath $m)".Trim() }
}

# Small files are compared with their checksum every time. A large one of the right size counts as there: reading it
# takes long, and its checksum was looked at when it was fetched.
function Test-Part($part) {
    $p = Find-Part $part
    if (-not $p) { return $false }
    if ($part.unpack) { return (Read-Mark $part) -eq $part.sha256 }
    if ($part.size -lt 50MB) { return Test-Sum $p $part }
    (Get-Item -LiteralPath $p).Length -eq $part.size
}

# The engine and the quick readers are built with Microsoft's Visual C++ Runtime. Most PCs have it from some other program.
function Test-Runtime {
    foreach ($f in 'msvcp140.dll', 'vcruntime140_1.dll') {
        $p = Join-Path ([Environment]::SystemDirectory) $f
        if (-not (Test-Path -LiteralPath $p)) { return $false }
        $v = (Get-Item -LiteralPath $p).VersionInfo
        if ($v.FileMajorPart -lt 14 -or ($v.FileMajorPart -eq 14 -and $v.FileMinorPart -lt 40)) { return $false }
    }
    $true
}

function Install-Runtime {
    Write-Host ''
    Write-Host 'Visual C++ Runtime from Microsoft, about 20 MB' -ForegroundColor Cyan
    Write-Host '      This PC has none, or an old one, and the other parts need it. Many programs and games use it too.'
    Write-Host '      Windows will ask whether its installer may make changes.'
    $a = (Read-Host '      Install it now? (Enter for yes, n for no)').Trim()
    if ($a -like 'n*') { throw "Without it YumeMiru can't translate. You can also install it yourself: $runtime" }
    New-Item -ItemType Directory -Force $downloads | Out-Null
    $f = Join-Path $downloads 'vc_redist.x64.exe'
    Push-Location -LiteralPath $downloads
    try { curl.exe --location --fail --retry 5 --retry-delay 3 --progress-bar --output 'vc_redist.x64.exe' $runtime } finally { Pop-Location }
    if ($LASTEXITCODE) { throw "The download stopped (curl says $LASTEXITCODE). Check the internet connection and start setup again." }
    $s = Get-AuthenticodeSignature -LiteralPath $f
    if ($s.Status -ne 'Valid' -or $s.SignerCertificate.Subject -notlike '*O=Microsoft Corporation,*') {
        Remove-Item -LiteralPath $f
        throw "What arrived isn't signed by Microsoft, so it was deleted. You can install it yourself: $runtime"
    }
    try { $p = Start-Process -FilePath $f -ArgumentList '/install', '/passive', '/norestart' -Wait -PassThru }
    catch { throw "The installer didn't start. Start setup again, and allow it when Windows asks." }
    Remove-Item -LiteralPath $f
    # 3010: it's in, and Windows wants to be restarted some time.
    if ($p.ExitCode -notin 0, 3010 -or -not (Test-Runtime)) { throw "The installer didn't finish (it says $($p.ExitCode)). Restart Windows and start setup again, or install it yourself: $runtime" }
    Write-Host '      Installed.' -ForegroundColor Green
}

# The largest graphics card's memory in GB, as Windows knows it. Built-in chips are left out as far as they can be told.
function Get-Card {
    $best = $null
    $class = 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}'
    foreach ($k in Get-ChildItem $class -ErrorAction SilentlyContinue) {
        $v = Get-ItemProperty -LiteralPath $k.PSPath -ErrorAction SilentlyContinue
        $size = $v.'HardwareInformation.qwMemorySize'
        if ($size -is [long] -or $size -is [uint64] -or $size -is [int]) {
            $gb = [Math]::Round($size / 1GB, 1)
            if (-not $best -or $gb -gt $best.gb) { $best = [pscustomobject]@{ name = $v.DriverDesc; gb = $gb } }
        }
    }
    $best
}

function Get-File($part) {
    $name = $part.id + [IO.Path]::GetExtension(([uri]$part.url).AbsolutePath)
    $done = Join-Path $downloads $name
    if ($From) {
        $leaf = Split-Path ([uri]$part.url).AbsolutePath -Leaf
        # Two of the files are called "inference", so a folder may also hold them under their names here.
        foreach ($n in $name, $leaf) {
            $p = Join-Path $From $n
            if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { continue }
            # Looked at before it's copied, so a wrong one isn't taken again and again.
            if (Test-Sum $p $part) { Copy-Item -LiteralPath $p -Destination $done; break }
            Write-Host "      $p is damaged or another version. It was left as it is, and isn't used." -ForegroundColor Yellow
        }
    }
    for ($try = 1; -not (Test-Path -LiteralPath $done); $try++) {
        # From inside the folder and by its plain name: some versions of curl can't handle every letter in a path.
        Push-Location -LiteralPath $downloads
        try { curl.exe --location --fail --retry 5 --retry-delay 3 --continue-at - --progress-bar --output "$name.part" $part.url } finally { Pop-Location }
        $code = $LASTEXITCODE
        $half = "$done.part"
        # 33 and 416: everything was there already.
        if ((Test-Path -LiteralPath $half) -and (Get-Item -LiteralPath $half).Length -eq $part.size) { Move-Item -LiteralPath $half -Destination $done; break }
        if ((Test-Path -LiteralPath $half) -and (Get-Item -LiteralPath $half).Length -gt $part.size) { Remove-Item -LiteralPath $half }
        if ($try -ge 3) { throw "The download stopped (curl says $code). Check the internet connection and start setup again: it carries on where it stopped." }
    }
    Write-Host '      Checking...'
    if (-not (Test-Sum $done $part)) {
        Remove-Item -LiteralPath $done
        throw "$($part.name) arrived damaged and was deleted. Start setup again to fetch it once more."
    }
    $done
}

function Expand-Part($file, $part) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $mark = Get-Mark $part
    if (Test-Path -LiteralPath $mark) { Remove-Item -LiteralPath $mark }
    $zip = [IO.Compression.ZipFile]::OpenRead($file)
    try {
        foreach ($e in $zip.Entries) {
            if (-not $e.Name) { continue }
            $one = $part.unpack.PSObject.Properties[$e.FullName]
            # With "*", every file goes into one folder.
            $to = if ($one) { $one.Value } elseif ($part.unpack.'*') { $part.unpack.'*' + '/' + $e.Name } else { continue }
            $to = Join-Path $root $to
            New-Item -ItemType Directory -Force (Split-Path $to -Parent) | Out-Null
            try { [IO.Compression.ZipFileExtensions]::ExtractToFile($e, $to, $true) }
            catch { throw "$to couldn't be written. If YumeMiru is open, quit it (right click the moon) and start setup again. $($_.Exception.Message)" }
        }
    } finally { $zip.Dispose() }
    Set-Content -LiteralPath $mark -Value $part.sha256 -Encoding ASCII
}

# How much room there is. Windows can't say it for a network folder without a drive letter.
function Get-Room($path) {
    try { (New-Object IO.DriveInfo ([IO.Path]::GetPathRoot($path))).AvailableFreeSpace } catch { $null }
}

# For -Check. The files of an unpacked part have no checksums of their own.
function Get-Version($part) {
    $m = Read-Mark $part
    if (-not $m) { 'there, version unknown' } elseif ($m -eq $part.sha256) { 'there' } else { 'there, but an older version: start setup to renew it' }
}

function Invoke-Check {
    $bad = 0
    foreach ($p in $parts) {
        $f = Find-Part $p
        $state = if (-not $f) { 'not there' } elseif ($p.unpack) { Get-Version $p } elseif (Test-Sum $f $p) { 'good' } else { $bad++; 'DAMAGED: delete it and start setup again' }
        '{0,-40} {1}' -f $p.name, $state
        if ($state -like 'DAMAGED*') { "    $f" }
    }
    '{0,-40} {1}' -f 'Visual C++ Runtime from Microsoft', $(if (Test-Runtime) { 'good' } else { 'not there, or too old' })
    if ($bad) { exit 1 }
}

try {
    if ($Check) { Invoke-Check; exit 0 }
    if ($From -and -not (Test-Path -LiteralPath $From -PathType Container)) { throw "There is no folder $From. Check the path after -From, and put it in quotes if it has spaces." }
    Write-Host ''
    Write-Host 'YumeMiru setup' -ForegroundColor Cyan
    Write-Host "Folder: $root"
    if (-not (Get-Command curl.exe -ErrorAction SilentlyContinue)) { throw 'This Windows has no curl.exe. Windows 10 version 1903 or newer is needed. The README also says how to fetch the files by hand.' }
    $size = @{}
    foreach ($w in 'best', 'light', 'all') { $size[$w] = ($parts | Where-Object { $_.for -eq $w -and -not (Test-Part $_) } | Measure-Object size -Sum).Sum }
    if (-not $Translator) {
        $card = Get-Card
        $pick = if ($card -and $card.gb -ge 7.5) { '1' } else { '2' }
        Write-Host ''
        if ($card) { Write-Host "Graphics card: $($card.name), $($card.gb) GB" } else { Write-Host 'No graphics card with memory of its own was found.' }
        Write-Host ''
        Write-Host 'Which translator do you want?'
        $big = $parts.Where({ $_.for -eq 'best' }).size
        $small = $parts.Where({ $_.for -eq 'light' }).size
        Write-Host "  1  Best quality     $((Get-Size $big).PadRight(10))needs a graphics card with 8 GB"
        Write-Host "  2  Lighter          $((Get-Size $small).PadRight(10))for smaller cards and heavy 3D games"
        Write-Host "  3  Both             $((Get-Size ($big[0] + $small[0])).PadRight(10))recommended with 8 GB: changes to the lighter one"
        Write-Host "                                by itself in heavy 3D games"
        Write-Host '  4  None             -         you have a language model of your own (.gguf)'
        $extra = if ($size.all) { "The other parts, $(Get-Size $size.all), are fetched too." } else { 'The other parts are there already.' }
        Write-Host $extra
        do { $a = (Read-Host "Type 1, 2, 3 or 4 (Enter for $pick)").Trim(); if (-not $a) { $a = $pick } } until ($a -in '1', '2', '3', '4')
        $Translator = @{ '1' = 'best'; '2' = 'light'; '3' = 'both'; '4' = 'none' }[$a]
    }
    $todo = @($parts | Where-Object { ($_.for -eq 'all' -or $Translator -eq 'both' -or $_.for -eq $Translator) -and -not (Test-Part $_) })
    if ($todo) {
        New-Item -ItemType Directory -Force $downloads | Out-Null
        $sum = ($todo | Measure-Object size -Sum).Sum
        # What an earlier try fetched is on the disk already.
        $had = (Get-ChildItem -LiteralPath $downloads -File | Measure-Object Length -Sum).Sum
        $free = Get-Room $root
        if ($null -ne $free -and $free -lt $sum - $had + 500MB) { throw "Not enough room: $(Get-Size ($sum - $had + 500MB)) are needed, and $(Get-Size $free) are free on this drive." }
        $n = 0
        foreach ($p in $todo) {
            $n++
            Write-Host ''
            Write-Host "[$n/$($todo.Count)] $($p.name), $(Get-Size $p.size)" -ForegroundColor Cyan
            Write-Host "      $($p.what)"
            Write-Host "      From $($p.page) ($($p.licence))"
            $f = Get-File $p
            if ($p.unpack) {
                Expand-Part $f $p
                Remove-Item -LiteralPath $f
            } else {
                $to = Join-Path $root $p.file
                New-Item -ItemType Directory -Force (Split-Path $to -Parent) | Out-Null
                Move-Item -LiteralPath $f -Destination $to -Force
            }
            Write-Host '      Checked and in its place.' -ForegroundColor Green
        }
    }
    if (-not (Test-Runtime)) { Install-Runtime }
    # Only goes when it's empty.
    if ((Test-Path -LiteralPath $downloads) -and -not (Get-ChildItem -LiteralPath $downloads -Force)) { Remove-Item -LiteralPath $downloads }
    Write-Host ''
    Write-Host 'Everything is there. Start YumeMiru.exe, then your game.' -ForegroundColor Green
    if ($Translator -eq 'none') { Write-Host 'First choose your model in YumeMiru''s window: Translation > Your own model.' }
} catch {
    Write-Host ''
    Write-Host $_.Exception.Message -ForegroundColor Red
    exit 1
}
