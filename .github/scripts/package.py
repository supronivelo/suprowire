"""Bundle the two native executables and their notices on each release runner."""

import hashlib
import json
import shutil
import subprocess
import sys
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


def package(version, target):
    windows = "windows" in target
    platform = target.replace("-unknown-", "-").replace("-apple-darwin", "-macos")
    platform = platform.replace("-pc-windows-msvc", "-windows")
    name = f"suprowire-{version}-{platform}"
    bundle = Path("target/bundle") / name
    (bundle / "bin").mkdir(parents=True)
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
