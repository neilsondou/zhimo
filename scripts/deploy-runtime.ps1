# 构建后运行：把 VC143 运行库复制到产物目录（app-local 部署）
$redist = "D:\VS\VC\Redist\MSVC\14.42.34433\x64\Microsoft.VC143.CRT"
$targets = @(
    "target\cuda-release\release",
    "target\release",
    "target\debug"
)
foreach ($t in $targets) {
    $dir = Join-Path $PSScriptRoot "..\$t"
    if (Test-Path $dir) {
        Copy-Item "$redist\*.dll" $dir -Force
        Write-Host "deployed VC143 runtime -> $dir"
    }
}