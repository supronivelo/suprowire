"""Bundle the two native executables and their notices on each release runner."""

import hashlib
import json
import select
import shutil
import subprocess
import sys
import tempfile
import uuid
from pathlib import Path
from platform import machine


def cargo(*args):
    return subprocess.check_output(["cargo", "+stable", *args], encoding="utf-8")


def notices(target, destination):
    # Include the dependency graph for this platform without the test fixtures.
    prefixes = ("license", "licence", "copying", "notice", "copyright")
    tree = cargo("tree", "--locked", "--target", target, "--edges", "normal,build",
                 "--prefix", "none", "--format", "{p}")
    used = {tuple(line.split()[:2]) for line in tree.splitlines()}
    metadata = json.loads(cargo("metadata", "--locked", "--format-version", "1",
                                "--filter-platform", target))
    with destination.open("w", encoding="utf-8") as output:
        for package in metadata["packages"]:
            key = package["name"], "v" + package["version"]
            if key not in used:
                continue
            used.remove(key)
            if package["name"] == "suprowire":
                continue
            print(*key, package["license"] or "", package["repository"] or "", file=output)
            for path in sorted(Path(package["manifest_path"]).parent.iterdir()):
                if path.name.lower().startswith(prefixes) and path.is_file():
                    print(path.name, path.read_text(encoding="utf-8", errors="replace"), sep="\n", file=output)
            print(file=output)
    if used:
        raise RuntimeError(f"Missing dependency metadata for {used}")


def check_mcp_reload(client):
    """Exercise an actual in-place update on native Linux and macOS runners."""
    with tempfile.TemporaryDirectory() as home:
        installed = Path(home) / ".local/bin/suprowire"
        installed.parent.mkdir(parents=True)
        state = Path(home) / "state"
        thread = str(uuid.uuid4())
        env = {"HOME": home, "CODEX_THREAD_ID": thread, "SUPROWIRE_STATE_DIR": str(state)}

        def install():
            staged = installed.with_suffix(".new")
            shutil.copyfile(client, staged)
            staged.chmod(0o700)
            staged.replace(installed)

        install()
        with subprocess.Popen([installed, "mcp", "--paired", "codex"], env=env, cwd=home,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
            try:
                init = {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                    "capabilities": {"extensions": {"io.modelcontextprotocol/ui": {}}}}}
                proc.stdin.write((json.dumps(init) + "\n").encode())
                proc.stdin.flush()
                if not select.select([proc.stdout], [], [], 15)[0] or "result" not in json.loads(proc.stdout.readline()):
                    raise RuntimeError("Failed to initialize the installed MCP server")
                # Only restoring the reader recreates this file. resources/list
                # needs a negotiated session and never registers a new reader.
                reader = state / f"notices-v1-codex-{thread}.lock"
                reader.rename(state / "before.lock")
                install()
                output, _ = proc.communicate(b'{"jsonrpc":"2.0","id":2,"method":"resources/list"}\n', timeout=15)
                reply = json.loads(output)
                if proc.returncode or reply["id"] != 2 or not reply["result"]["resources"] or not reader.exists():
                    raise RuntimeError("The installed MCP server failed to reload in place")
            finally:
                if proc.poll() is None:
                    proc.kill()
    print("Verified in-place MCP reload", flush=True)


def package(version, target):
    windows = "windows" in target
    platform = target.replace("-unknown-", "-").replace("-apple-darwin", "-macos")
    platform = platform.replace("-pc-windows-msvc", "-windows")
    name = f"suprowire-{version}-{platform}"
    # Keep the experimental Windows build distinct from the signed release set.
    arm_preview = target == "aarch64-pc-windows-msvc"
    if arm_preview:
        name += "-preview"
    bundle = Path("target/bundle") / name
    (bundle / "bin").mkdir(parents=True)
    if arm_preview:
        for filename in ["Test-SuproWire.ps1", "TESTING.md"]:
            shutil.copyfile(Path("scripts/windows-arm64") / filename, bundle / filename)
    for filename in ["LICENSE", "README.md", "SECURITY.md", "CONTRIBUTING.md"]:
        shutil.copyfile(filename, bundle / filename)
    shutil.copytree("docs", bundle / "docs")
    (bundle / "web/assets").mkdir(parents=True)
    shutil.copyfile("web/assets/suprowire-share.jpg", bundle / "web/assets/suprowire-share.jpg")
    (bundle / "cloudflare").mkdir()
    shutil.copyfile("cloudflare/README.md", bundle / "cloudflare/README.md")
    notices(target, bundle / "THIRD-PARTY-NOTICES.txt")
    with (bundle / "SHA256SUMS").open("w", encoding="ascii", newline="\n") as sums:
        for binary in ["suprowire", "suprowire-server"]:
            filename = binary + (".exe" if windows else "")
            path = bundle / "bin" / filename
            shutil.copy2(Path("target/release") / filename, path)
            data = path.read_bytes()
            if target == "aarch64-apple-darwin" and machine() != "arm64":
                # Intel macOS can verify the Mach-O and its ad hoc signature, but cannot run it.
                subprocess.run(["lipo", path, "-verify_arch", "arm64"], check=True)
                subprocess.run(["codesign", "--verify", "--strict", path], check=True)
                if version.encode() not in data:
                    raise RuntimeError(f"Missing package version in {filename}")
            else:
                reported = subprocess.check_output([str(path), "--version"], text=True).strip()
                if reported != f"{binary} {version}":
                    raise RuntimeError(f"Wrong executable version: {reported}")
                if binary == "suprowire" and not windows:
                    check_mcp_reload(path)
            checksum = hashlib.sha256(data).hexdigest()
            print(f"{checksum}  bin/{filename}", file=sums)
    archive = Path(shutil.make_archive(f"dist/archives/{name}", "zip" if windows else "gztar", "target/bundle", name))
    # Compute on the build runner, before the artifact is uploaded.
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    archive.with_name(archive.name + ".sha256").write_text(
        f"{digest}  {archive.name}\n", encoding="ascii", newline="\n"
    )


if __name__ == "__main__":
    package(*sys.argv[1:])
