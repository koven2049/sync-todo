[CmdletBinding()]
param(
    [string]$FromDir = "",
    [switch]$Yes
)

$ErrorActionPreference = "Stop"

$Repo = if ($env:SYNC_TODO_REPO) { $env:SYNC_TODO_REPO } else { "koven2049/agent-todo" }
$Root = if ($env:AGENT_TODOS_HOME) { $env:AGENT_TODOS_HOME } else { Join-Path $env:USERPROFILE ".agent-todos" }
$Platform = "windows-x86_64"

$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("sync-todo-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

try {
    $PkgDir = $null

    if ($FromDir) {
        if (-not (Test-Path -Path $FromDir -PathType Container)) {
            throw "FromDir does not exist: $FromDir"
        }
        $DirectTodo = Join-Path $FromDir "bin\todo.exe"
        $LocalZip = Join-Path $FromDir "sync-todo-$Platform.zip"
        if (Test-Path -Path $DirectTodo -PathType Leaf) {
            $PkgDir = $FromDir
        } elseif (Test-Path -Path $LocalZip -PathType Leaf) {
            $ExtractDir = Join-Path $TempDir "pkg"
            Expand-Archive -Path $LocalZip -DestinationPath $ExtractDir -Force
            $PkgDir = $ExtractDir
        } else {
            throw "FromDir must contain bin\todo.exe or sync-todo-$Platform.zip: $FromDir"
        }
    } else {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        $ZipUrl = "https://github.com/$Repo/releases/latest/download/sync-todo-$Platform.zip"
        $ZipPath = Join-Path $TempDir "sync-todo-$Platform.zip"
        Invoke-WebRequest -Uri $ZipUrl -OutFile $ZipPath -UseBasicParsing
        $ExtractDir = Join-Path $TempDir "pkg"
        Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force
        $PkgDir = $ExtractDir
    }

    $SrcTodo = Join-Path $PkgDir "bin\todo.exe"
    if (-not (Test-Path -Path $SrcTodo -PathType Leaf)) {
        throw "bin\todo.exe not found in package: $PkgDir"
    }

    $BinDir = Join-Path $Root "bin"
    $UiDir = Join-Path $Root "ui"
    $SkillDir = Join-Path $Root "skill\sync-todo"
    New-Item -ItemType Directory -Force -Path $BinDir, $UiDir, $SkillDir | Out-Null

    $NormalizedBinDir = [System.IO.Path]::GetFullPath($BinDir).TrimEnd('\', '/') + [System.IO.Path]::DirectorySeparatorChar
    $GetBinProcesses = {
        Get-Process -Name "agent-todo", "todo" -ErrorAction SilentlyContinue | Where-Object {
            try {
                $procPath = $_.Path
                if ([string]::IsNullOrWhiteSpace($procPath)) {
                    return $false
                }
                $fullProcPath = [System.IO.Path]::GetFullPath($procPath)
                return $fullProcPath.StartsWith($NormalizedBinDir, [System.StringComparison]::OrdinalIgnoreCase)
            } catch {
                return $false
            }
        }
    }

    $RunningProcs = @(& $GetBinProcesses)
    if ($RunningProcs.Count -gt 0) {
        foreach ($proc in $RunningProcs) {
            try {
                if ($proc.MainWindowHandle -ne [IntPtr]::Zero) {
                    $null = $proc.CloseMainWindow()
                }
            } catch {}
        }

        for ($attempt = 0; $attempt -lt 10; $attempt++) {
            Start-Sleep -Milliseconds 300
            $Remaining = @(& $GetBinProcesses)
            if ($Remaining.Count -eq 0) {
                break
            }
            if ($attempt -eq 1) {
                foreach ($proc in $Remaining) {
                    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
                }
            }
        }

        $StillRunning = @(& $GetBinProcesses)
        if ($StillRunning.Count -gt 0) {
            foreach ($proc in $StillRunning) {
                Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
            }
            Start-Sleep -Milliseconds 300
        }
    }

    $TodoExe = Join-Path $BinDir "todo.exe"
    Copy-Item -Path $SrcTodo -Destination $TodoExe -Force

    $SrcAgentTodo = Join-Path $PkgDir "bin\agent-todo.exe"
    $AgentTodoExe = Join-Path $BinDir "agent-todo.exe"
    if (Test-Path -Path $SrcAgentTodo -PathType Leaf) {
        Copy-Item -Path $SrcAgentTodo -Destination $AgentTodoExe -Force
    }

    $SrcUi = Join-Path $PkgDir "ui\index.html"
    if (Test-Path -Path $SrcUi -PathType Leaf) {
        Copy-Item -Path $SrcUi -Destination (Join-Path $UiDir "index.html") -Force
    }

    $SrcSkill = Join-Path $PkgDir "skill\sync-todo\SKILL.md"
    if (Test-Path -Path $SrcSkill -PathType Leaf) {
        Copy-Item -Path $SrcSkill -Destination (Join-Path $SkillDir "SKILL.md") -Force
    }

    $env:AGENT_TODOS_HOME = $Root
    & $TodoExe init | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "todo.exe init failed with exit code $LASTEXITCODE"
    }

    if ($Yes) {
        & $TodoExe agents --all
        if ($LASTEXITCODE -ne 0) {
            throw "todo.exe agents --all failed with exit code $LASTEXITCODE"
        }
    }

    $DefaultRoot = Join-Path $env:USERPROFILE ".agent-todos"
    $NormalizedRoot = [System.IO.Path]::GetFullPath($Root).TrimEnd('\', '/')
    $NormalizedDefault = [System.IO.Path]::GetFullPath($DefaultRoot).TrimEnd('\', '/')
    if (($env:NO_PERSIST_ENV -ne "1") -and (-not [string]::Equals($NormalizedRoot, $NormalizedDefault, [System.StringComparison]::OrdinalIgnoreCase))) {
        [Environment]::SetEnvironmentVariable("AGENT_TODOS_HOME", $Root, "User")
    }

    if (($env:NO_AUTOSTART -ne "1") -and (Test-Path -Path $AgentTodoExe -PathType Leaf)) {
        $StartupDir = [Environment]::GetFolderPath("Startup")
        if ($StartupDir) {
            New-Item -ItemType Directory -Force -Path $StartupDir | Out-Null
            $ShortcutPath = Join-Path $StartupDir "AgentTodo.lnk"
            $WshShell = New-Object -ComObject WScript.Shell
            $Shortcut = $WshShell.CreateShortcut($ShortcutPath)
            $Shortcut.TargetPath = $AgentTodoExe
            $Shortcut.WorkingDirectory = $Root
            $Shortcut.Description = "AgentTodo Sticky Note"
            $Shortcut.Save()
        }
    }

    if (($env:NO_LAUNCH -ne "1") -and (Test-Path -Path $AgentTodoExe -PathType Leaf)) {
        Start-Process -FilePath $AgentTodoExe -WorkingDirectory $Root
    }

    $ConfigPath = Join-Path $Root "config.json"
    Write-Host "Installed sync-todo ($Platform)"
    Write-Host "CLI:    $TodoExe"
    Write-Host "Config: $ConfigPath"
} finally {
    if (Test-Path -Path $TempDir) {
        Remove-Item -Path $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
