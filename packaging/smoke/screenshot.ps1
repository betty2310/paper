# Saves the whole Windows desktop as a PNG. The driver has no screenshots on
# Windows, so the smoke run takes them from the screen.
#   powershell -File screenshot.ps1 <png>
param([string]$Path)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$bitmap = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
$graphics = [System.Drawing.Graphics]::FromImage($bitmap)
$graphics.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
$bitmap.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
Write-Output "$Path $($bounds.Width)x$($bounds.Height)"
