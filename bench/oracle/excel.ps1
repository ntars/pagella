param(
    [Parameter(Mandatory = $true)][string]$CaseDir,
    [string]$OutDir = "corpus/oracle-out/xlsx"
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$source = Get-ChildItem -LiteralPath $CaseDir -Filter *.xlsx | Select-Object -First 1
if ($null -eq $source) { throw "no .xlsx in $CaseDir" }

$excel = New-Object -ComObject Excel.Application
$excel.Visible = $false
$excel.DisplayAlerts = $false
$book = $excel.Workbooks.Open($source.FullName)
$excel.CalculateFull()
$used = $book.ActiveSheet.UsedRange
$rows = $used.Rows.Count
$columns = $used.Columns.Count
$formulas = 0
foreach ($cell in $used.Cells) {
    if ($cell.HasFormula) { $formulas++ }
}
$target = Join-Path $OutDir ($source.BaseName + ".pdf")
$book.ExportAsFixedFormat(0, $target)
$book.Close($false)
$excel.Quit()

[pscustomobject]@{
    case_id = $source.BaseName
    metrics = [ordered]@{
        structural_rows     = [int]$rows
        structural_columns  = [int]$columns
        structural_formulas = [int]$formulas
        geometry_max_delta  = 0.0
        pixel_ssim          = 1.0
    }
} | ConvertTo-Json -Depth 5 -Compress
