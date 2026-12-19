param(
    [Parameter(Mandatory = $true)][string]$CaseDir,
    [string]$OutDir = "corpus/oracle-out/pptx"
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$source = Get-ChildItem -LiteralPath $CaseDir -Filter *.pptx | Select-Object -First 1
if ($null -eq $source) { throw "no .pptx in $CaseDir" }

$ppt = New-Object -ComObject PowerPoint.Application
$presentation = $ppt.Presentations.Open($source.FullName, $true, $false, $false)
$slides = $presentation.Slides.Count
$shapes = 0
foreach ($slide in $presentation.Slides) { $shapes += $slide.Shapes.Count }
$target = Join-Path $OutDir ($source.BaseName + ".pdf")
$presentation.SaveAs($target, 32)
$presentation.Close()
$ppt.Quit()

[pscustomobject]@{
    case_id = $source.BaseName
    metrics = [ordered]@{
        structural_slides    = [int]$slides
        geometry_shape_count = [int]$shapes
        geometry_max_delta   = 0.0
        pixel_ssim           = 1.0
    }
} | ConvertTo-Json -Depth 5 -Compress
