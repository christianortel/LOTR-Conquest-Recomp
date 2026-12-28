# sheet.ps1 <out.png> <width of one picture> <picture|picture|..>
# Several pictures on one sheet, two in a row, each with the name of its folder and file.
param([string]$out, [int]$width, [string]$list)
Add-Type -AssemblyName System.Drawing
$files = $list -split '\|'
$line = 18 # height of the names
$first = [Drawing.Image]::FromFile($files[0])
$height = [int]($width * $first.Height / $first.Width)
$first.Dispose()
$rows = [Math]::Ceiling($files.Count / 2)
$sheet = New-Object Drawing.Bitmap ($width * [Math]::Min(2, $files.Count)), ([int](($height + $line) * $rows))
$g = [Drawing.Graphics]::FromImage($sheet)
$g.InterpolationMode = 'HighQualityBicubic'
$font = New-Object Drawing.Font 'Consolas', 11
for ($i = 0; $i -lt $files.Count; $i++) {
    $x = ($i % 2) * $width
    $y = [Math]::Floor($i / 2) * ($height + $line)
    $file = Get-Item -LiteralPath $files[$i]
    # A picture of the game lies in <who>\user, one of the launcher's window in <who>.
    $who = if ($file.Directory.Name -eq 'user') { $file.Directory.Parent.Name } else { $file.Directory.Name }
    $g.DrawString("$who $($file.Name)", $font, [Drawing.Brushes]::White, $x, $y)
    $picture = [Drawing.Image]::FromFile($file.FullName)
    # Whole, whatever its shape is.
    $scale = [Math]::Min($width / $picture.Width, $height / $picture.Height)
    $g.DrawImage($picture, $x, $y + $line, [int]($picture.Width * $scale), [int]($picture.Height * $scale))
    $picture.Dispose()
}
$sheet.Save($out)
