# process-screenshot.ps1 -- prepare screenshot captures for docs/screenshots/:
# crop terminal emulator chrome when present, and scrub embedded PNG metadata.
#
# Maintainer tool for the screenshot capture protocol -- see docs/SCREENSHOTS.md.
#
# NOTE: keep this file ASCII-only. PowerShell 5.1 misdecodes BOM-less .ps1
# files containing multibyte UTF-8 characters as ANSI, causing parse errors.
#
# -- WHAT IT DOES, IN ORDER --------------------------------------------------
#
# For each input PNG:
#
#   1. TERMINAL CHROME CROP (only with -Crop). Windows Terminal / conhost
#      captures include the tab strip / title bar at the top. Detection is
#      per-image -- do NOT hardcode pixel counts or colors: chrome height
#      varies with font size, zoom, DPI, and emulator version, and chrome
#      color varies with theme. Method: sample rows at 9 evenly spaced
#      x-positions; a row is "chrome" while at least half the samples match
#      the baseline chrome color. Mode-based rather than uniformity-based
#      because the tab strip contains TEXT (tab titles, buttons), so chrome
#      rows are not pixel-uniform -- but text is always a minority of row
#      width. Guards reject chrome-less images (baseline color dominating
#      deep in the image) and sub-15px false positives.
#
#      Cropping is OPT-IN because row analysis cannot distinguish terminal
#      emulator chrome from ANY uniform strip at the top of an image -- in
#      particular the window title bar in GUI captures, which is part of the
#      intended composition and must NOT be cropped. The operator knows
#      whether a capture is a terminal shot; pass -Crop only for those.
#
#   2. METADATA SCRUB (both paths, unconditionally). PNGs can embed metadata
#      chunks (tEXt/zTXt/iTXt/eXIf/tIME/...): capture time, software name,
#      potentially worse depending on the capture tool. Rather than auditing
#      what any specific tool embeds, scrub universally: copy only whitelisted
#      chunks (IHDR, PLTE, IDAT, IEND) byte-for-byte into the output.
#      Uncropped image data stays byte-identical -- no recompression, no
#      quality loss, no size growth -- and everything non-whitelisted is
#      provably absent. Note even System.Drawing's encoder emits ancillary
#      chunks (sRGB/gAMA/pHYs), so cropped output is filtered too; dropping
#      color/dpi chunks is display-neutral for screen captures, which are
#      sRGB square-pixel by nature.
#
# Known limitation: if the terminal content background is nearly the chrome
# color (exotic light themes), nothing diverges and no crop happens. ALWAYS
# verify results by viewing them -- the protocol requires viewing every
# committed PNG anyway (serial-mask check).
#
# -- USAGE -------------------------------------------------------------------
#
#   powershell -NoProfile -ExecutionPolicy Bypass -Command "& '<path-to-script>' '<file>' ['<file2>' ...] [-Crop] [-OutDir <dir>] [-InPlace]"
#
#   Invoke with -Command and the & operator as shown. Do NOT use -File:
#   powershell -File silently misbinds array parameters in some PowerShell
#   versions -- the script runs but processes nothing (verified empirically).
#
#   <file(s)>   One or more PNG paths.
#   -Crop       Enable terminal-chrome detection/cropping. Pass ONLY for
#               terminal emulator captures -- GUI window title bars trigger
#               the same detector and must not be cropped.
#   -OutDir     Output directory, original filenames kept. Default: alongside
#               each input with ".processed.png" suffix.
#   -InPlace    Overwrite each input file with the processed result.
#
# Input must be PNG; other formats are skipped (re-encoding JPEGs as PNG would
# be lossy). Imaging is System.Drawing (ships with .NET Framework on every
# Windows box -- no installs). Windows-only by design; this is a Windows
# capture workflow.

param(
    [Parameter(Mandatory = $true, Position = 0, ValueFromPipeline = $true, ValueFromRemainingArguments = $true)]
    [string[]]$Path,
    [switch]$Crop,
    [string]$OutDir,
    [switch]$InPlace
)

begin {
    Add-Type -AssemblyName System.Drawing

    function Test-ColorMatch([System.Drawing.Color]$a, [System.Drawing.Color]$b, [int]$tol) {
        return ([Math]::Abs([int]$a.R - [int]$b.R) -le $tol -and
                [Math]::Abs([int]$a.G - [int]$b.G) -le $tol -and
                [Math]::Abs([int]$a.B - [int]$b.B) -le $tol)
    }

    # Returns the first content row index, or -1 when no chrome is detected.
    function Find-ChromeBoundary([System.Drawing.Bitmap]$bmp) {
        $tolerance = 6
        $sampleCount = 9
        $xs = @()
        for ($i = 1; $i -le $sampleCount; $i++) {
            $xs += [int]($bmp.Width * $i / ($sampleCount + 1))
        }
        $baselineRow = 3
        if ($bmp.Height -le $baselineRow + 1) { return -1 }
        $chrome = $bmp.GetPixel($xs[0], $baselineRow)

        # Baseline sanity: most samples in the baseline row must agree with the
        # chrome candidate, otherwise this image doesn't have detectable chrome.
        $agree = 0
        foreach ($x in $xs) {
            if (Test-ColorMatch ($bmp.GetPixel($x, $baselineRow)) $chrome $tolerance) { $agree++ }
        }
        if ($agree -lt [int]($sampleCount / 2)) { return -1 }

        # No-chrome guard: if the chrome candidate color also dominates deep in
        # the image (certainly content down there), the image never had chrome --
        # it IS the content background. Prevents solid colored rows inside
        # chrome-less images from faking a boundary.
        $deepRow = [int]($bmp.Height * 0.8)
        $deepChromeish = 0
        foreach ($x in $xs) {
            if (Test-ColorMatch ($bmp.GetPixel($x, $deepRow)) $chrome $tolerance) { $deepChromeish++ }
        }
        if ($deepChromeish -ge [int]($sampleCount / 2)) { return -1 }

        $maxScan = [Math]::Min(250, $bmp.Height - 1)
        for ($y = $baselineRow + 1; $y -le $maxScan; $y++) {
            $chromeish = 0
            foreach ($x in $xs) {
                if (Test-ColorMatch ($bmp.GetPixel($x, $y)) $chrome $tolerance) { $chromeish++ }
            }
            if ($chromeish -lt [int]($sampleCount / 2)) {
                # Minimum-run guard: real terminal chrome is always at least
                # ~15px tall; a "boundary" in the first few rows is a false
                # trigger (title-bar antialiasing, solid first content row).
                if ($y -lt 15) { return -1 }
                return $y
            }
        }
        return -1
    }

    # Copies only whitelisted PNG chunks (IHDR/PLTE/IDAT/IEND) byte-for-byte.
    # Returns a hashtable with Bytes (scrubbed bytes, $null on failure),
    # Dropped (list of dropped chunk type names), Error (message on failure).
    function Convert-PngScrubbed([byte[]]$bytes) {
        $ms = New-Object System.IO.MemoryStream
        $ms.Write($bytes, 0, 8)
        $pos = 8
        $dropped = @()
        $whitelist = @('IHDR', 'PLTE', 'IDAT', 'IEND')
        $ok = $false
        while ($pos + 8 -le $bytes.Length) {
            $len = ([int]$bytes[$pos] -shl 24) -bor ([int]$bytes[$pos+1] -shl 16) -bor ([int]$bytes[$pos+2] -shl 8) -bor [int]$bytes[$pos+3]
            if ($len -lt 0 -or $pos + 12 + $len -gt $bytes.Length) { break }
            $type = [System.Text.Encoding]::ASCII.GetString($bytes, $pos + 4, 4)
            $total = 12 + $len
            if ($whitelist -contains $type) {
                $ms.Write($bytes, $pos, $total)
            } else {
                $dropped += $type
            }
            $pos += $total
            if ($type -eq 'IEND') { $ok = $true; break }
        }
        if (-not $ok) {
            $ms.Dispose()
            return @{ Bytes = $null; Dropped = $dropped; Error = 'malformed PNG (no complete IEND chunk)' }
        }
        $result = $ms.ToArray()
        $ms.Dispose()
        return @{ Bytes = $result; Dropped = $dropped; Error = $null }
    }

    function Test-PngSignature([byte[]]$bytes) {
        $sig = [byte[]](137, 80, 78, 71, 13, 10, 26, 10)
        if ($bytes.Length -lt 8) { return $false }
        for ($i = 0; $i -lt 8; $i++) {
            if ($bytes[$i] -ne $sig[$i]) { return $false }
        }
        return $true
    }
}

process {
    foreach ($file in $Path) {
        $full = Resolve-Path $file -ErrorAction SilentlyContinue
        if (-not $full) { Write-Warning "not found: $file"; continue }

        $rawBytes = [System.IO.File]::ReadAllBytes($full.Path)
        if (-not (Test-PngSignature $rawBytes)) {
            Write-Warning "$($full.Path): not a PNG -- skipped"
            continue
        }

        if ($InPlace) {
            $out = $full.Path
        }
        elseif ($OutDir) {
            if (-not (Test-Path $OutDir)) { New-Item -ItemType Directory -Path $OutDir | Out-Null }
            $out = Join-Path $OutDir ([System.IO.Path]::GetFileName($full.Path))
        }
        else {
            $out = [System.IO.Path]::Combine(
                [System.IO.Path]::GetDirectoryName($full.Path),
                [System.IO.Path]::GetFileNameWithoutExtension($full.Path) + ".processed.png")
        }

        $bmp = [System.Drawing.Bitmap]::FromFile($full.Path)
        $cropY = -1
        if ($Crop) { $cropY = Find-ChromeBoundary $bmp }

        $workBytes = $rawBytes
        $cropMsg = 'no chrome'
        if ($cropY -gt 0) {
            # Crop into a MemoryStream -- no temp file needed, and the bitmap
            # is fully disposed before the output write (the source file can
            # stay locked while a Bitmap backed by it is alive).
            $cropH = $bmp.Height - $cropY
            $dstBmp = New-Object System.Drawing.Bitmap($bmp.Width, $cropH)
            $g = [System.Drawing.Graphics]::FromImage($dstBmp)
            $g.DrawImage($bmp,
                (New-Object System.Drawing.Rectangle(0, 0, $bmp.Width, $cropH)),
                (New-Object System.Drawing.Rectangle(0, $cropY, $bmp.Width, $cropH)),
                [System.Drawing.GraphicsUnit]::Pixel)
            $g.Dispose()
            $memStream = New-Object System.IO.MemoryStream
            $dstBmp.Save($memStream, [System.Drawing.Imaging.ImageFormat]::Png)
            $workBytes = $memStream.ToArray()
            $memStream.Dispose()
            $dstBmp.Dispose()
            $cropMsg = "cropped ${cropY}px chrome"
        }
        $bmp.Dispose()

        # Scrub BOTH paths: re-encoding drops source metadata but the encoder
        # writes its own ancillary chunks (sRGB/gAMA/pHYs), so chunk-filter
        # unconditionally for a uniform, provably minimal output profile.
        $res = Convert-PngScrubbed $workBytes
        if ($null -eq $res.Bytes) {
            Write-Warning "$($full.Path): $($res.Error) -- skipped"
            continue
        }
        [System.IO.File]::WriteAllBytes($out, $res.Bytes)
        if ($res.Dropped.Count -gt 0) {
            $droppedList = ($res.Dropped | Select-Object -Unique) -join ', '
            Write-Output "$($full.Path): $cropMsg; scrubbed chunks [$droppedList] -> $out"
        }
        else {
            Write-Output "$($full.Path): $cropMsg; already clean -> $out"
        }
    }
}
