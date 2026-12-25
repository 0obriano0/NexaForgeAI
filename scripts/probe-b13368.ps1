param(
    [string]$Engine='E:\NexaForgeData\engines\llama.cpp\b13368',
    [string]$VcVars='E:\DevTools\VSBuildTools\VC\Auxiliary\Build\vcvars64.bat'
)
$ErrorActionPreference='Stop'
Set-Location (Join-Path $PSScriptRoot '..')
if($Engine -notmatch '^[A-Za-z]:\\' -or $VcVars -notmatch '^[A-Za-z]:\\[A-Za-z0-9_ .\\()-]+\.bat$'){throw 'Require local paths'}
$expected=Get-Content src-tauri/src/engines/b13368.json -Raw |ConvertFrom-Json
foreach($file in Get-ChildItem -LiteralPath $Engine -Filter '*.dll' -Force){
    if(!$expected.PSObject.Properties[$file.Name]){throw 'Unexpected library'}
}
foreach($item in $expected.PSObject.Properties){
    $path=Join-Path $Engine $item.Name
    if(((Get-Item -LiteralPath $path).Attributes -band [IO.FileAttributes]::ReparsePoint) -or (Get-FileHash -LiteralPath $path).Hash -ne $item.Value){throw "Unverified $path"}
}
New-Item -ItemType Directory -Path .cache -Force | Out-Null
& cmd.exe /d /s /c "call `"$VcVars`" >nul && cl /nologo /EHsc /MD /O2 /Fo.cache\probe41.obj /Fe.cache\probe41.exe scripts\probe-b13368.cpp" | Out-Host
if ($LASTEXITCODE -ne 0) {throw 'Build failed'}
$names=& .\.cache\probe41.exe (Join-Path $Engine 'llama.dll')
if ($LASTEXITCODE -ne 0 -or !$names){throw 'Engine probe failed'}
$names | Sort-Object -Unique
