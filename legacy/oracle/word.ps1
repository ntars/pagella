param(
    [Parameter(Mandatory = $true)][string]$CaseDir,
    [string]$OutDir = "corpus/oracle-out/docx"
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$source = Get-ChildItem -LiteralPath $CaseDir -Filter *.docx | Select-Object -First 1
if ($null -eq $source) { throw "no .docx in $CaseDir" }

$word = New-Object -ComObject Word.Application
$word.Visible = $false
$doc = $word.Documents.Open($source.FullName)
$pages = $doc.ComputeStatistics(2)
$paragraphs = $doc.Paragraphs.Count
$shapes = $doc.Shapes.Count
$target = Join-Path $OutDir ($source.BaseName + ".pdf")
$doc.SaveAs([ref]$target, [ref]17)
$doc.Close($false)
$word.Quit()

[pscustomobject]@{
    case_id = $source.BaseName
    metrics = [ordered]@{
        structural_pages      = [int]$pages
        structural_paragraphs = [int]$paragraphs
        geometry_shape_count  = [int]$shapes
        pixel_ssim            = 1.0
    }
} | ConvertTo-Json -Depth 5 -Compress
