# OCR a screenshot with the built-in Windows.Media.Ocr engine (zh-Hans-CN).
# Run with Windows PowerShell 5.1: powershell.exe -NoProfile -File ocr-screenshot.ps1 -InFile x.png
param(
    [Parameter(Mandatory = $true)][string]$InFile,
    [string]$OutFile = "",
    [string]$Language = "zh-Hans-CN"
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapDecoder, Windows.Graphics.Imaging, ContentType = WindowsRuntime]
$null = [Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType = WindowsRuntime]
$null = [Windows.Globalization.Language, Windows.Globalization, ContentType = WindowsRuntime]

$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq "AsTask" -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
})[0]
function Await($operation, $resultType) {
    $asTask = $asTaskGeneric.MakeGenericMethod($resultType)
    $task = $asTask.Invoke($null, @($operation))
    $task.Wait(-1) | Out-Null
    return $task.Result
}

$fullPath = (Resolve-Path -LiteralPath $InFile).Path
$file = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync($fullPath)) ([Windows.Storage.StorageFile])
$stream = Await ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
$decoder = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
$bitmap = Await ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
$lang = New-Object Windows.Globalization.Language($Language)
$engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($lang)
if ($null -eq $engine) { throw "OCR engine unavailable for $Language" }
$result = Await ($engine.RecognizeAsync($bitmap)) ([Windows.Media.Ocr.OcrResult])
$linesOut = @()
foreach ($line in $result.Lines) {
    $words = @()
    foreach ($word in $line.Words) {
        $r = $word.BoundingRect
        $words += [ordered]@{ text = $word.Text; x = [Math]::Round($r.X, 1); y = [Math]::Round($r.Y, 1); w = [Math]::Round($r.Width, 1); h = [Math]::Round($r.Height, 1) }
    }
    $linesOut += [ordered]@{ text = $line.Text; words = $words }
}
$payload = [ordered]@{
    engine = "Windows.Media.Ocr"; language = $Language; source = $fullPath; width = $bitmap.PixelWidth; height = $bitmap.PixelHeight;
    lineCount = $linesOut.Count; text = $result.Text; lines = $linesOut;
}
if (-not $OutFile) { $OutFile = [System.IO.Path]::ChangeExtension($fullPath, ".ocr.json") }
$json = $payload | ConvertTo-Json -Depth 8
Set-Content -LiteralPath $OutFile -Value $json -Encoding UTF8
Write-Output ("OCR_OK lines={0} chars={1} output={2}" -f $linesOut.Count, $result.Text.Length, $OutFile)
