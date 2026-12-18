# Exercise cleanup failures using the script and executables from the unpacked ZIP.
param([Parameter(Mandatory)][string]$TestScript)
$ErrorActionPreference = 'Stop'

# Hold an exclusive Windows handle from the moment the test enters its scratch directory.
function Push-Location {
    param([string]$LiteralPath)
    Microsoft.PowerShell.Management\Push-Location -LiteralPath $LiteralPath
    $fixture.path = $LiteralPath
    $fixture.lock = [IO.File]::Open((Join-Path $LiteralPath $fixture.name), 'CreateNew', 'ReadWrite', 'None')
}

foreach ($file in 'test.sqlite3', 'held.lock') {
    $fixture = @{ name = $file; path = $null; lock = $null }
    $failure = $null
    try {
        try {
            & $TestScript
        } catch {
            $failure = $_.Exception.Message
        }
        if ($null -eq $fixture.lock) { throw "Could not set up the file lock. $failure" }
        if ($file -eq 'test.sqlite3') {
            if ($failure -notlike '*suprowire-server:*') { throw "Lost the startup error. $failure" }
        } elseif ($failure -notlike 'Cleanup incomplete.*') {
            throw "A successful exchange must fail if cleanup fails. $failure"
        }
    } finally {
        if ($null -ne $fixture.lock) {
            $fixture.lock.Dispose()
            Remove-Item -LiteralPath $fixture.path -Recurse -Force
        }
    }
}
Write-Output 'PASS - locked files preserve server errors and prevent a false success'
