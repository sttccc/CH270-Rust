"""Compare the local Windows build, package and source files without extraction."""

import argparse
from hashlib import file_digest
from pathlib import Path
import tomllib
from zipfile import BadZipFile, ZipFile


ROOT = Path(__file__).resolve().parents[2]


def checksum(path: Path) -> str:
    with path.open("rb") as stream:
        digest = file_digest(stream, "sha256").hexdigest()
    record = path.with_name(path.name + ".sha256").read_text(encoding="ascii")
    if record.strip() != f"{digest}  {path.name}":
        raise ValueError(f"Checksum mismatch for {path.name}")
    return digest


def manifest(preview: Path) -> dict[str, Path]:
    # Maintain an independent allowlist. Never trust the entire staging folder,
    # which may include local reports or settings from a previous preview.
    docs = (
        "README.md", "使用说明.txt", "LICENSE", "CHANGELOG.md", "ROADMAP.md",
        "docs/architecture/架构说明.md", "docs/protocol/底座通信.md",
        "docs/development/工作区.md",
    )
    files = {item: ROOT / item for item in docs}
    for item in ("ch270.exe", "ch270.exe.sha256", "docs/CH270.glb"):
        files[item] = preview / item
    for path in (ROOT / "docs/images").glob("CH270*"):
        if path.suffix in {".png", ".webp"}:
            files[path.relative_to(ROOT).as_posix()] = path
    for path in (ROOT / "sensors/notices").iterdir():
        if path.suffix in {".txt", ".zip"}:
            files[f"licenses/{path.name}"] = path
    for required in (
        "docs/images/CH270.png", "docs/images/CH270-studio.png", "docs/images/CH270-mach120.png",
        "docs/images/CH270-case-067.png", "docs/images/CH270-names.png",
        "docs/images/CH270-control.png", "docs/images/CH270-home-airflow.png",
        "docs/images/CH270-card.png", "docs/images/CH270-fan-detail.png",
        "docs/images/CH270-closeup.png", "docs/images/CH270-tour.webp", "licenses/Sources.txt",
    ):
        if required not in files:
            raise ValueError(f"Missing source asset {required}")
    return files


def verify(dist: Path) -> None:
    with (ROOT / "Cargo.toml").open("rb") as cargo:
        version = tomllib.load(cargo)["package"]["version"]
    name = f"CH270-Rust-v{version}-Windows-x64"
    preview = dist / "preview" / name
    archive = dist / "packages" / f"{name}.zip"
    digest = checksum(archive)
    checksum(preview / "ch270.exe")
    files = manifest(preview)
    with files["docs/CH270.glb"].open("rb") as model:
        if model.read(4) != b"glTF":
            raise ValueError("Invalid GLB header")
    with ZipFile(archive) as package:
        expected = {f"{name}/{item}" for item in files}
        names = package.namelist()
        if len(names) != len(set(names)):
            raise ValueError("Duplicate ZIP entry")
        if set(names) != expected:
            raise ValueError(f"Missing or unexpected files: {sorted(expected ^ set(names))}")
        for item, source in files.items():
            entry = package.getinfo(f"{name}/{item}")
            if entry.file_size != source.stat().st_size:
                raise ValueError(f"Size mismatch for {item}")
            with package.open(entry) as packed, source.open("rb") as local:
                if file_digest(packed, "sha256").digest() != file_digest(local, "sha256").digest():
                    raise ValueError(f"Content mismatch for {item}")
    print(f"Verified {len(files)} files in {archive.name}")
    print(f"SHA256  {digest}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=ROOT / "dist", help="Build output directory")
    try:
        verify(parser.parse_args().dist)
    except (BadZipFile, OSError, ValueError, RuntimeError) as error:
        parser.exit(1, f"Validation failed: {error}\n")
