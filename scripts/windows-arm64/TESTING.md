# SuproWire for Windows 11 on ARM

This ZIP contains the native ARM64 command-line client and local server.
Leave your Claude Code and Codex setup as it is. Automatic chat setup is
available on Linux and macOS.

Check **Settings > System > About > System type** first. This ZIP is for
ARM-based Windows PCs. On Intel or AMD PCs, use the x64 Windows ZIP instead.

1. Download the ZIP ending in `aarch64-windows.zip`, `SHA256SUMS` and
   `SHA256SUMS.sig` from the same [GitHub release](https://github.com/supronivelo/suprowire/releases).
   Put those three files in an empty folder. SuproWire signs the checksum
   list with Ed25519. The Windows executables have no Authenticode signature.

   Only the signature check below needs Node.js 18 or later. Run it in
   PowerShell in that folder. If this PC has no Node.js, copy `SHA256SUMS`
   and `SHA256SUMS.sig` to a trusted computer with Node.js and run the
   command there. Continue only if it prints `Valid signature`.

   ```powershell
   node -e "const fs=require('node:fs'),crypto=require('node:crypto'),key={format:'jwk',key:{kty:'OKP',crv:'Ed25519',x:'_nbbNBu-9rndiN4lfPKtuOVLoBsDKObViR6MXk_umDo'}}; if(!crypto.verify(null,fs.readFileSync('SHA256SUMS'),key,fs.readFileSync('SHA256SUMS.sig'))) process.exit(1); console.log('Valid signature')"
   ```

   Before extracting, compare the ZIP hash on the Windows PC to the matching
   line in the verified copy of `SHA256SUMS`. If you used another computer,
   read the expected hash there.
   Only continue if the names and hashes match. Letter case can differ.

   ```powershell
   Get-FileHash .\suprowire-*-aarch64-windows.zip -Algorithm SHA256 | Format-List
   Select-String -Path .\SHA256SUMS -Pattern 'aarch64-windows\.zip$'
   ```

2. Extract into a fresh private folder outside any project. Open PowerShell
   in the folder containing this file and run these commands individually.

   ```powershell
   .\bin\suprowire.exe --version
   .\bin\suprowire-server.exe --version
   ```

3. If both versions print, review the included script and run the local test.

   ```powershell
   .\Test-SuproWire.ps1
   ```

The script checks both executable hashes and ARM64 headers, starts a temporary
server on 127.0.0.1, and sends `ping` and `pong` between two test mailboxes.
It stops the server and removes its temporary data when done. It uses no
SuproWire Cloud account, AI tools, project files or existing profiles.

Please report the two version lines and the final `PASS` line. If Windows
blocks the script, the two version lines alone are useful. Leave your
security settings unchanged. For other errors, share only the failing step
and a redacted error. Keep your paths, keys and profiles private. If cleanup
fails, close any program holding the test files and delete only the temporary
folder named in the warning.
