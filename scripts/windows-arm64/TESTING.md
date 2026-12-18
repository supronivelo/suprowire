# SuproWire for Windows 11 on ARM

This preview contains the native ARM64 command-line client and local server.
It is a GitHub Actions build without a release signature. Windows automatic
chat setup is unavailable. Leave your Claude Code and Codex setup as it is.

Check **Settings > System > About > System type** first. This ZIP is for
ARM-based Windows PCs. On Intel or AMD PCs, use the x64 Windows ZIP instead.

1. Download the ZIP from the SuproWire Windows ARM64 preview run on GitHub.
   In PowerShell, open the download folder and run the command below.
   Check that the hash for your ZIP matches the SHA-256 on the run's summary
   page before you extract it.

   ```powershell
   Get-FileHash .\suprowire-*-aarch64-windows-preview.zip -Algorithm SHA256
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
