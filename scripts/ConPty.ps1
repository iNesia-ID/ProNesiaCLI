param([string]$CommandBase64, [string]$WorkingDirectory, [int]$Columns = 100, [int]$Rows = 30)
$ErrorActionPreference = 'Stop'
$sourcePath = Join-Path $PSScriptRoot '..\bridge\conpty.cs'
try {
    Add-Type -Path $sourcePath -ReferencedAssemblies System.dll,System.Core.dll,System.Web.Extensions.dll
    $commandLine = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($CommandBase64))
    $exitCode = [ProNesiaConPty]::Run($commandLine, $WorkingDirectory, $Columns, $Rows)
    exit $exitCode
} catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    exit 1
}
