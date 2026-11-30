# crop-terminal-shot.ps1 — crop terminal emulator chrome off screenshot captures.
#
# Maintainer tool for docs/screenshots/ retakes (see docs/RELEASE.md item 5).
# Windows Terminal (and conhost) captures include the tab strip / title bar at
# the top; the TUI/CLI content must start at the first content row instead.
#
# ── METHOD (read this before adapting or debugging) ─────────────────────────
#
# Do NOT hardcode pixel counts or colors: chrome height varies with terminal
# font size, zoom, DPI, and emulator version, and chrome color varies with
# theme. Instead, detect the boundary per image:
#
#   1. Establish the chrome color from an early row (row 3 — row 0/1 can carry
#      edge antialiasing artifacts) sampled at 9 evenly spaced x-positions.
#   2. Scan downward. A row is "chrome" while at least half of its samples
#      match the chrome color within a small per-channel tolerance. The first
#      row where fewer than half match is the crop boundary.
#
# Why mode-based rather than uniformity-based: the tab strip contains TEXT
# (tab titles, buttons), so chrome rows are not pixel-uniform — but text is
# always a minority of any row's width, so most samples in a chrome row are
# still chrome-colored. Conversely, in content rows nearly all samples are the
# terminal background (non-chrome), even rows full of text. The transition is
# therefore sharp. Content-zone padding rows are uniform too — but in the
# content background color, not the chrome color, so they don't confuse the
# detector. (Measured on real captures: chrome rows uniform (46,46,46) at all
# sample columns, content padding uniform (12,12,12).)
#
# Known limitation: if the terminal content background is nearly the same
# color as the chrome (exotic light themes), nothing diverges and the script
# crops nothing. ALWAYS verify the result by viewing it — the release checklist
# requires viewing every committed PNG anyway (serial-mask check).
#
# ── USAGE ───────────────────────────────────────────────────────────────────
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/crop-terminal-shot.ps1 <file(s)> [-OutDir <dir>] [-InPlace]
#
#   <file(s)>   One or more PNG paths (piped input also accepted).
#   -OutDir     Output directory, original filenames kept. Default: alongside
#               each input with ".cropped.png" suffix.
#   -InPlace    Overwrite each input file with the cropped result.
#
# Imaging is System.Drawing (ships with .NET Framework on every Windows box —
# no installs). Windows-only by design; this is a Windows capture workflow.

param(
    [Parameter(Mandatory = $true, Position = 0, ValueFromPipeline = $true)]
    [string[]]$Path,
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
        # the image (certainly content down there), the image never had chrome —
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
                # ~20px tall; a "boundary" in the first few rows is a false
                # trigger (title-bar antialiasing, solid first content row).
                if ($y -lt 15) { return -1 }
                return $y
            }
        }
        return -1
    }
}

process {
    foreach ($file in $Path) {
        $full = Resolve-Path $file -ErrorAction SilentlyContinue
        if (-not $full) { Write-Warning "not found: $file"; continue }

        $bmp = [System.Drawing.Bitmap]::FromFile($full.Path)
        $cropY = Find-ChromeBoundary $bmp
        if ($cropY -le 0) {
            $bmp.Dispose()
            Write-Output "$($full.Path): no chrome detected — left unchanged"
            continue
        }

        $cropH = $bmp.Height - $cropY
        $dstBmp = New-Object System.Drawing.Bitmap($bmp.Width, $cropH)
        $g = [System.Drawing.Graphics]::FromImage($dstBmp)
        $g.DrawImage($bmp,
            (New-Object System.Drawing.Rectangle(0, 0, $bmp.Width, $cropH)),
            (New-Object System.Drawing.Rectangle(0, $cropY, $bmp.Width, $cropH)),
            [System.Drawing.GraphicsUnit]::Pixel)
        $g.Dispose()
        $bmp.Dispose()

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
                [System.IO.Path]::GetFileNameWithoutExtension($full.Path) + ".cropped.png")
        }

        # Write to a temp file first — System.Drawing cannot save over the file
        # it loaded (the source stays locked even after Dispose on some runtimes).
        $tmp = "$out.tmp-crop.png"
        $dstBmp.Save($tmp, [System.Drawing.Imaging.ImageFormat]::Png)
        $dstBmp.Dispose()
        Move-Item -Force $tmp $out
        Write-Output "$($full.Path): cropped ${cropY}px of chrome -> $out"
    }
}
