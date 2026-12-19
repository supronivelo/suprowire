# Run from an extracted Windows ARM64 ZIP. Use only disposable local profiles.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

# An emulated shell can report its own architecture instead of the host's.
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT -or
    ($env:PROCESSOR_ARCHITECTURE -ne 'ARM64' -and $env:PROCESSOR_ARCHITEW6432 -ne 'ARM64' -and
     [Environment]::GetEnvironmentVariable('PROCESSOR_ARCHITECTURE', 'Machine') -ne 'ARM64')) {
    throw 'This test requires Windows on ARM64. On Intel or AMD PCs, use the x64 Windows ZIP instead.'
}

$client = Join-Path $PSScriptRoot 'bin/suprowire.exe'
$server = Join-Path $PSScriptRoot 'bin/suprowire-server.exe'
$checksums = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'SHA256SUMS')
foreach ($file in $client, $server) {
    $name = Split-Path $file -Leaf
    $digest = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash
    if ($checksums -notcontains "$digest  bin/$name") { throw "Checksum mismatch for $name" }

    # An x64 executable could pass --version under emulation. Check the PE machine too.
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($file))
    try {
        $reader.BaseStream.Position = 0x3c
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0xaa64) {
            throw "$name is not a native Windows ARM64 executable"
        }
    } finally {
        $reader.Dispose()
    }
    & $file --version
    if ($LASTEXITCODE -ne 0) { throw "Cannot start $name" }
}

function Invoke-SuproWireTestClient {
    $result = & $client @args
    if ($LASTEXITCODE -ne 0) { throw "Client command failed ($($args[0]))" }
    ($result -join "`n") | ConvertFrom-Json
}

$work = Join-Path ([IO.Path]::GetTempPath()) ("suprowire-" + [guid]::NewGuid())
$oldState = $env:SUPROWIRE_STATE_DIR
$process = $null
$passed = $false
New-Item -ItemType Directory -Path $work | Out-Null
Push-Location -LiteralPath $work
try {
    $env:SUPROWIRE_STATE_DIR = Join-Path $work 'state'
    $start = [Diagnostics.ProcessStartInfo]::new($server, 'serve --db test.sqlite3 --host 127.0.0.1 --port 0')
    $start.WorkingDirectory = $work
    $start.UseShellExecute = $false
    $start.RedirectStandardError = $true
    $start.CreateNoWindow = $true
    $process = [Diagnostics.Process]::Start($start)
    $ready = $process.StandardError.ReadLineAsync()
    if (-not $ready.Wait(15000)) { throw 'The local test server did not start within 15 seconds' }
    if ([string]::IsNullOrWhiteSpace($ready.Result)) { throw 'The local test server exited before listening' }
    if ($ready.Result -notmatch '^SuproWire listening on (127\.0\.0\.1:\d+)$') {
        throw "The local test server did not start. $($ready.Result)"
    }
    $invite = & $server bootstrap test alice --db test.sqlite3 --url "http://$($Matches[1])"
    if ($LASTEXITCODE -ne 0) { throw 'Local bootstrap failed' }
    # Windows PowerShell 5.1 can write a BOM when opening stdin, before it
    # encodes the pipeline. Both encodings must leave the URL unprefixed.
    $inputBefore = [Console]::InputEncoding
    $outputBefore = $OutputEncoding
    $hasPreamble = $PSVersionTable.PSVersion.Major -eq 5 -and $inputBefore.GetPreamble().Length -gt 0
    try {
        $OutputEncoding = [Text.UTF8Encoding]::new($false)
        if ($hasPreamble) { [Console]::InputEncoding = $OutputEncoding }
        $invite | & $client internal enroll --profile owner | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'Local enrollment failed' }
    } finally {
        $OutputEncoding = $outputBefore
        if ($hasPreamble) { [Console]::InputEncoding = $inputBefore }
    }
    Invoke-SuproWireTestClient internal register code --out code --profile owner | Out-Null
    Invoke-SuproWireTestClient internal register review --out review --profile owner | Out-Null
    $sent = Invoke-SuproWireTestClient send alice/test/code --body ping --profile review --idempotency-key ([guid]::NewGuid())
    $thread = $sent.message.thread_id
    $inbox = Invoke-SuproWireTestClient inbox --profile code
    if ($inbox.messages[0].body -ne 'ping' -or $inbox.messages[0].id -ne $sent.message.id) {
        throw 'The code mailbox did not receive ping'
    }
    $reply = Invoke-SuproWireTestClient reply $thread --body pong --profile code --idempotency-key ([guid]::NewGuid())
    $history = Invoke-SuproWireTestClient thread $thread --profile review
    if ($history.messages.Count -ne 2 -or $history.messages[0].id -ne $sent.message.id -or
        $history.messages[1].id -ne $reply.message.id -or $history.messages[1].body -ne 'pong' -or
        $history.messages[1].thread_id -ne $thread -or $history.messages[1].previous_message_id -ne $sent.message.id) {
        throw 'The review mailbox did not receive pong in the original thread'
    }
    $passed = $true
} finally {
    $env:SUPROWIRE_STATE_DIR = $oldState
    Pop-Location
    try {
        if ($null -ne $process) {
            try {
                if (-not $process.HasExited) { $process.Kill() }
                $process.WaitForExit()
            } finally {
                $process.Dispose()
            }
        }
        # A scanner can briefly hold the database open after server exit.
        for ($attempt = 1; $attempt -le 3; $attempt++) {
            try {
                Remove-Item -LiteralPath $work -Recurse -Force
                break
            } catch {
                if ($attempt -eq 3) { throw }
                Start-Sleep -Milliseconds 250
            }
        }
    } catch {
        $notice = "Cleanup incomplete. Remove the private test folder $work once it is unlocked."
        if ($passed) { throw $notice }
        # Do not let a second failure hide the original error.
        Write-Warning $notice -WarningAction Continue
    }
}
Write-Output 'PASS - native Windows ARM64 client and server, ping and pong in the same thread'
