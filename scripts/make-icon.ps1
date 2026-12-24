# Render the two folded bands of the original N monogram into Windows icon sizes.
Add-Type -AssemblyName System.Drawing
$folder = Join-Path $PSScriptRoot '..\src-tauri\icons'
New-Item -ItemType Directory -Path $folder -Force | Out-Null
$sizes = 16,32,48,64,128,256
$frames = foreach($size in $sizes) {
    $bitmap = [Drawing.Bitmap]::new($size,$size)
    $g = [Drawing.Graphics]::FromImage($bitmap)
    $g.SmoothingMode = 'AntiAlias'
    $g.ScaleTransform(($size/32),($size/32))
    function Draw-Band([string]$color, [int[]]$coords) {
        $points = for ($i=0;$i -lt $coords.Length;$i+=2) { [Drawing.Point]::new($coords[$i],$coords[$i+1]) }
        $brush = [Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml($color))
        $g.FillPolygon($brush,[Drawing.Point[]]$points)
        $brush.Dispose()
    }
    Draw-Band '#6497ff' @(2,29,2,7,9,3,9,25)
    Draw-Band '#7957f6' @(23,7,30,3,30,25,23,29)
    Draw-Band '#aa94ff' @(2,7,9,3,30,25,23,29)
    $ms = [IO.MemoryStream]::new()
    $bitmap.Save($ms,[Drawing.Imaging.ImageFormat]::Png)
    if ($size -eq 256) { [IO.File]::WriteAllBytes((Join-Path $folder 'icon.png'),$ms.ToArray()) }
    ,$ms.ToArray()
    $g.Dispose()
    $bitmap.Dispose()
    $ms.Dispose()
}
$writer = [IO.BinaryWriter]::new([IO.File]::Create((Join-Path $folder 'icon.ico')))
try {
    $writer.Write([uint16]0)
    $writer.Write([uint16]1)
    $writer.Write([uint16]$sizes.Count)
    $offset = 6 + 16*$sizes.Count
    for ($i=0;$i -lt $sizes.Count;$i++) {
        $writer.Write([byte]($sizes[$i]%256))
        $writer.Write([byte]($sizes[$i]%256))
        $writer.Write([uint16]0)
        $writer.Write([uint16]1)
        $writer.Write([uint16]32)
        $writer.Write([int]$frames[$i].Length)
        $writer.Write([int]$offset)
        $offset += $frames[$i].Length
    }
    foreach ($frame in $frames) { $writer.Write([byte[]]$frame) }
} finally { $writer.Dispose() }
