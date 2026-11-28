[CmdletBinding(DefaultParameterSetName = 'Install')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Install')]
    [string]$Binary,
    [Parameter(ParameterSetName = 'Install')]
    [string]$Pythonw,
    [Parameter(ParameterSetName = 'Install')]
    [string]$Producer,
    [Parameter(ParameterSetName = 'Install')]
    [string]$Export,
    [Parameter(ParameterSetName = 'Install')]
    [string]$CindyData,
    [Parameter(ParameterSetName = 'Install')]
    [string]$Workspace,
    [Parameter(ParameterSetName = 'Install')]
    [ValidatePattern('^[A-Za-z0-9-]{1,40}$')]
    [string]$Instance = 'default',
    [Parameter(ParameterSetName = 'Install')]
    [switch]$Activate,
    [Parameter(Mandatory, ParameterSetName = 'Restore')]
    [switch]$Restore,
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'CindyDashboard/gpui'),
    [string]$ShortcutPath = (Join-Path ([Environment]::GetFolderPath('Programs')) 'Cindy Dashboard.lnk')
)

$ErrorActionPreference = 'Stop'
$InstallDir = [IO.Path]::GetFullPath($InstallDir)
$ShortcutPath = [IO.Path]::GetFullPath($ShortcutPath)
if ([IO.Path]::GetExtension($ShortcutPath) -ine '.lnk') {
    throw 'ShortcutPath must have the .lnk extension.'
}
$backup = Join-Path $InstallDir 'legacy-shortcut.lnk'
$versions = Join-Path $InstallDir 'versions'
$versionsPrefix = $versions + [IO.Path]::DirectorySeparatorChar

function Test-InstalledDashboard([string]$Path) {
    return $Path -and [IO.Path]::IsPathRooted($Path) -and
        [IO.Path]::GetFullPath($Path).StartsWith($versionsPrefix, [StringComparison]::OrdinalIgnoreCase) -and
        [IO.Path]::GetFileName($Path) -ieq 'cindy-dashboard.exe'
}
$wsh = New-Object -ComObject WScript.Shell
if ($Restore) {
    if (!(Test-Path -LiteralPath $backup -PathType Leaf)) {
        throw "The original shortcut backup is missing at $backup"
    }
    if (Test-Path -LiteralPath $ShortcutPath -PathType Leaf) {
        $current = $wsh.CreateShortcut($ShortcutPath)
        if (!(Test-InstalledDashboard $current.TargetPath)) {
            throw "The shortcut points outside this GPUI installation at $ShortcutPath"
        }
    }
    Copy-Item -LiteralPath $backup -Destination $ShortcutPath -Force
    Write-Output "Restored $ShortcutPath"
    return
}

if ($Producer -and $Export) {
    throw 'Specify either Producer or Export.'
}
$legacy = $null
if (Test-Path -LiteralPath $ShortcutPath -PathType Leaf) {
    $legacy = $wsh.CreateShortcut($ShortcutPath)
}
if (!$Pythonw) {
    if ($legacy -and [IO.Path]::GetFileName($legacy.TargetPath) -ieq 'pythonw.exe') {
        $Pythonw = $legacy.TargetPath
    } elseif (Test-Path -LiteralPath $backup -PathType Leaf) {
        $Pythonw = $wsh.CreateShortcut($backup).TargetPath
    } else {
        $Pythonw = (Get-Command pythonw.exe -CommandType Application -ErrorAction Stop).Source
    }
}
if (!$Producer -and !$Export) {
    $Producer = Join-Path $env:LOCALAPPDATA 'CindyDashboard/export-progress.py'
}

$binaryPath = (Get-Item -LiteralPath $Binary).FullName
$pythonPath = (Get-Item -LiteralPath $Pythonw).FullName
$sourcePath = (Get-Item -LiteralPath $(if ($Producer) { $Producer } else { $Export })).FullName
$tools = Join-Path (Split-Path -Parent $PSScriptRoot) 'tools'
$version = Join-Path $versions ("{0}-{1}" -f (Get-Date -Format 'yyyyMMdd-HHmmss'), [guid]::NewGuid().ToString('N').Substring(0,8))
$null = New-Item -ItemType Directory -Path $version -Force
$app = Join-Path $version 'cindy-dashboard.exe'
Copy-Item -LiteralPath $binaryPath -Destination $app
foreach ($script in @('gpui_feed.py', 'exportfeed.py', 'datalayer.py')) {
    Copy-Item -LiteralPath (Join-Path $tools $script) -Destination $version
}
$cfg = @{
    python = $pythonPath
    worker = Join-Path $version 'gpui_feed.py'
    stateDir = Join-Path $InstallDir 'state'
    instance = $Instance
}
if ($Producer) { $cfg.producer = $sourcePath } else { $cfg.export = $sourcePath }
if ($CindyData) { $cfg.cindyData = (Get-Item -LiteralPath $CindyData).FullName }
if ($Workspace) { $cfg.workspace = $Workspace }
[IO.File]::WriteAllText((Join-Path $version 'dashboard.json'), ($cfg | ConvertTo-Json))
Write-Output "Staged $app"

if ($Activate) {
    if (!(Test-Path -LiteralPath $backup -PathType Leaf)) {
        if (!$legacy -or !$legacy.TargetPath -or (Test-InstalledDashboard $legacy.TargetPath)) {
            throw 'The original shortcut is required for reversible activation.'
        }
        Copy-Item -LiteralPath $ShortcutPath -Destination $backup
    }
    $staged = Join-Path $version 'Cindy Dashboard.lnk'
    $next = $wsh.CreateShortcut($staged)
    $next.TargetPath = $app
    $next.WorkingDirectory = $version
    $next.Description = 'Cindy Dashboard'
    $next.IconLocation = "$app,0"
    $next.Save()
    Copy-Item -LiteralPath $staged -Destination $ShortcutPath -Force
    Write-Output "Updated $ShortcutPath"
    Write-Output "Original shortcut at $backup"
}
