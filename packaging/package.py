"""Build native Zpurge installers using the locked Cargo project."""
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import tarfile
import tempfile

HERE = Path(__file__).resolve().parent
BUILD = ["cargo", "build", "--locked", "--release", "--bin", "zpurge"]


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def verify_binary(binary, version):
    output = subprocess.check_output([binary, "--version"], text=True, timeout=30)
    if output.strip() != f"zpurge {version}":
        raise RuntimeError(f"Unexpected version from {binary}: {output!r}")


def linux(target, version, work, out):
    arch = {"x86_64": "amd64", "aarch64": "arm64"}[platform.machine()]
    run(*BUILD)
    stage = work / f"zpurge-{version}-linux-{arch}"
    stage.mkdir()
    binary = stage / "zpurge"
    shutil.copy(target / "release/zpurge", binary)
    run("strip", "--strip-unneeded", binary)
    verify_binary(binary, version)
    for file in ("linux/zpurge.desktop", "linux/install.sh", "zpurge.png", "LICENSE-LUCIDE"):
        path = Path(shutil.copy(HERE / file, stage))
        path.chmod(0o755 if file.endswith(".sh") else 0o644)
    run("desktop-file-validate", stage / "zpurge.desktop")

    # Local builds may link newer glibc symbols than the release container.
    versions = subprocess.check_output(["readelf", "--version-info", binary], text=True)
    required = max(tuple(map(int, v.split("."))) for v in re.findall(r"GLIBC_([\d.]+)", versions))
    glibc = ".".join(map(str, required))
    env = dict(os.environ, ARCH=arch, VERSION=version, GLIBC=glibc)
    for fmt in ("deb", "rpm", "archlinux"):
        run("nfpm", "package", "--config", HERE / "linux/nfpm.yaml",
            "--packager", fmt, "--target", out, cwd=stage, env=env)
    with tarfile.open(out / f"{stage.name}.tar.gz", "w:gz") as archive:
        archive.add(stage, arcname=stage.name)


def macos(target, version, work, out):
    triples = ["aarch64-apple-darwin", "x86_64-apple-darwin"]
    for triple in triples:
        run(*BUILD, "--target", triple, env=dict(os.environ, MACOSX_DEPLOYMENT_TARGET="12.0"))

    volume = work / "volume"
    app = volume / "Zpurge.app"
    contents = app / "Contents"
    resources = contents / "Resources"
    resources.mkdir(parents=True)
    (volume / "Applications").symlink_to("/Applications")
    binary = contents / "MacOS/zpurge"
    binary.parent.mkdir()
    run("lipo", "-create", *(target / t / "release/zpurge" for t in triples), "-output", binary)
    run("lipo", binary, "-verify_arch", "arm64", "x86_64")
    shutil.copy(HERE / "LICENSE-LUCIDE", resources)
    icons = work / "Zpurge.iconset"
    icons.mkdir()
    for size in (16, 32, 128, 256, 512):
        for scale in (1, 2):
            suffix = "@2x" if scale == 2 else ""
            path = icons / f"icon_{size}x{size}{suffix}.png"
            pixels = str(size * scale)
            run("sips", "-z", pixels, pixels, HERE / "zpurge.png", "--out", path)
    run("iconutil", "-c", "icns", icons, "-o", resources / "Zpurge.icns")
    (contents / "Info.plist").write_bytes(plistlib.dumps({
        "CFBundleIdentifier": "app.zpurge.desktop",
        "CFBundleName": "Zpurge",
        "CFBundleExecutable": "zpurge",
        "CFBundleIconFile": "Zpurge.icns",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "LSMinimumSystemVersion": "12.0",
        "NSHighResolutionCapable": True,
        "NSDesktopFolderUsageDescription": "扫描桌面上的文件，供你审查磁盘占用。",
        "NSDocumentsFolderUsageDescription": "扫描文稿中的文件，供你审查磁盘占用。",
        "NSDownloadsFolderUsageDescription": "扫描下载的文件，供你审查磁盘占用。",
    }))
    run("codesign", "--force", "--sign", "-", app)
    run("codesign", "--verify", "--strict", app)
    verify_binary(binary, version)
    dmg = out / f"Zpurge-{version}-macos-universal.dmg"
    run("hdiutil", "create", "-volname", "Zpurge", "-srcfolder", volume, "-format", "UDZO", dmg)
    run("hdiutil", "verify", dmg)


def windows(target, version, work, out):
    run(*BUILD, "--target", "x86_64-pc-windows-msvc")
    binary = target / "x86_64-pc-windows-msvc/release/zpurge.exe"
    verify_binary(binary, version)
    nsis = shutil.which("makensis") or Path(os.environ["ProgramFiles(x86)"]) / "NSIS/makensis.exe"
    installer = out / f"Zpurge-{version}-windows-x64-setup.exe"
    run(nsis, "/WX", "/INPUTCHARSET", "UTF8",
        f"/DVERSION={version}", f"/DBINARY={binary}", f"/DOUTPUT={installer}",
        HERE / "windows/installer.nsi")


def main():
    os.chdir(HERE.parent)
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version=1"]))
    version = next(p["version"] for p in metadata["packages"] if p["name"] == "zpurge")
    target = Path(metadata["target_directory"])
    dist = target / "dist"
    dist.mkdir(exist_ok=True, parents=True)
    package = {"Linux": linux, "Darwin": macos, "Windows": windows}[platform.system()]
    with tempfile.TemporaryDirectory(dir=target) as tmp:
        work = Path(tmp)
        out = work / "dist"
        out.mkdir()
        package(target, version, work, out)
        for file in out.iterdir():
            checksum = hashlib.sha256(file.read_bytes()).hexdigest()
            (dist / f"{file.name}.sha256").write_text(f"{checksum}  {file.name}\n", encoding="utf-8")
            print(file.replace(dist / file.name))


if __name__ == "__main__":
    main()
