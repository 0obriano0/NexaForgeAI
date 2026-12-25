param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('Dev', 'Build')]
    [string]$Mode
)

$ErrorActionPreference = 'Stop'

function Get-NsisInstallers {
    param([string]$Directory)

    if (Test-Path -LiteralPath $Directory -PathType Container) {
        Get-ChildItem -LiteralPath $Directory -Filter '*.exe' -File
    }
}

$devMutex = $null
$ownsDevMutex = $false

try {
    $projectRoot = Split-Path -Parent $PSScriptRoot
    Set-Location -LiteralPath $projectRoot

    if (-not (Test-Path -LiteralPath 'package.json' -PathType Leaf) -or
        -not (Test-Path -LiteralPath 'src-tauri\tauri.conf.json' -PathType Leaf)) {
        throw '找不到專案設定。請確認腳本位於完整的 NexaForge AI 原始碼目錄。'
    }

    if ($Mode -eq 'Dev') {
        # 同一個 Windows 工作階段內，每個專案只允許一個開發啟動程序。
        $projectBytes = [Text.Encoding]::UTF8.GetBytes($projectRoot.ToUpperInvariant())
        $sha256 = [Security.Cryptography.SHA256]::Create()
        try {
            $projectKey = [BitConverter]::ToString($sha256.ComputeHash($projectBytes))
        }
        finally {
            $sha256.Dispose()
        }
        $devMutex = [Threading.Mutex]::new($false, "Local\NexaForgeAI.Dev.$projectKey")
        try {
            $ownsDevMutex = $devMutex.WaitOne(0)
        }
        catch [Threading.AbandonedMutexException] {
            $ownsDevMutex = $true
        }

        $debugExe = Join-Path $projectRoot 'src-tauri\target\debug\nexaforge-ai.exe'
        $sessionId = [Diagnostics.Process]::GetCurrentProcess().SessionId
        $runningDebugApp = Get-Process -Name 'nexaforge-ai' -ErrorAction SilentlyContinue |
            Where-Object { $_.SessionId -eq $sessionId -and $_.Path -eq $debugExe } |
            Select-Object -First 1
        if ($runningDebugApp) {
            Write-Host '正在通知已開啟的 NexaForge AI 開發版。'
            try {
                $notification = Start-Process -FilePath $debugExe -WorkingDirectory (Join-Path $projectRoot 'src-tauri') -WindowStyle Hidden -PassThru
                try {
                    if (-not $notification.WaitForExit(10000)) {
                        throw '通知程序未在 10 秒內結束。請查看既有的開發版視窗。'
                    }
                    if ($notification.ExitCode -ne 0) {
                        throw "通知程序失敗（退出碼 $($notification.ExitCode)）。"
                    }
                }
                finally {
                    $notification.Dispose()
                }
            }
            catch {
                throw "無法通知已開啟的開發版。$($_.Exception.Message)"
            }
            exit 0
        }

        if (-not $ownsDevMutex) {
            Write-Host 'NexaForge AI 開發版正在啟動或編譯。請等待原本的命令視窗完成。'
            exit 0
        }
    }

    $cargoHome = 'E:\DevTools\Rust\cargo'
    $rustupHome = 'E:\DevTools\Rust\rustup'
    $cargoBin = Join-Path $cargoHome 'bin'
    if ((Test-Path -LiteralPath (Join-Path $cargoBin 'cargo.exe') -PathType Leaf) -and
        (Test-Path -LiteralPath $rustupHome -PathType Container)) {
        $env:CARGO_HOME = $cargoHome
        $env:RUSTUP_HOME = $rustupHome
        $env:Path = "$cargoBin;$env:Path"
    }

    $npm = Get-Command npm.cmd -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if (-not $npm) {
        throw '找不到 npm。請確認 Node.js 和 npm 已備妥，並且可以從 PATH 找到。'
    }
    if (-not (Get-Command cargo.exe -CommandType Application -ErrorAction SilentlyContinue)) {
        throw '找不到 Cargo。請確認 Rust 已備妥，並且可以從 PATH 找到。'
    }
    if (-not (Test-Path -LiteralPath 'node_modules\.bin\tauri.cmd' -PathType Leaf)) {
        throw '找不到專案的 Tauri CLI。請先備妥專案的 npm 相依套件。'
    }

    if ($Mode -eq 'Dev') {
        Write-Host '正在啟動 NexaForge AI 開發版。請保持此視窗開啟。'
        if ($env:NEXA_AUTOMATION -eq '1') {
            & $npm.Source run tauri -- dev --no-watch
        } else {
            & $npm.Source run tauri -- dev
        }
        $npmExitCode = $LASTEXITCODE
        if ($npmExitCode -ne 0) {
            Write-Host "啟動失敗（退出碼 $npmExitCode）。請查看上方的錯誤訊息。"
        }
        exit $npmExitCode
    }

    $bundleDirectory = Join-Path $projectRoot 'src-tauri\target\release\bundle\nsis'
    $previousInstallers = @{}
    foreach ($installer in (Get-NsisInstallers $bundleDirectory)) {
        $previousInstallers[$installer.FullName] = $installer
    }

    Write-Host '正在打包 NexaForge AI 的 NSIS 安裝檔。'
    & $npm.Source run tauri -- build --bundles nsis
    $npmExitCode = $LASTEXITCODE
    if ($npmExitCode -ne 0) {
        Write-Host "打包失敗（退出碼 $npmExitCode）。請查看上方的錯誤訊息。"
        exit $npmExitCode
    }

    $currentInstallers = @(Get-NsisInstallers $bundleDirectory | Where-Object {
        $previous = $previousInstallers[$_.FullName]
        $_.Length -gt 0 -and (
            -not $previous -or
            $_.Length -ne $previous.Length -or
            $_.LastWriteTimeUtc -ne $previous.LastWriteTimeUtc -or
            $_.CreationTimeUtc -ne $previous.CreationTimeUtc
        )
    })
    if ($currentInstallers.Count -eq 0) {
        throw "打包指令已結束，但在下列位置找不到本次新增或更新的非空白 NSIS 安裝檔。$([Environment]::NewLine)$bundleDirectory"
    }

    Write-Host '打包完成。本次產生的安裝檔如下。'
    foreach ($installer in $currentInstallers) {
        Write-Host "  $($installer.FullName)"
    }
    exit 0
}
catch {
    [Console]::Error.WriteLine("NexaForge AI 工具執行失敗。$($_.Exception.Message)")
    exit 1
}
finally {
    if ($devMutex) {
        try {
            if ($ownsDevMutex) {
                $devMutex.ReleaseMutex()
            }
        }
        finally {
            $devMutex.Dispose()
        }
    }
}
