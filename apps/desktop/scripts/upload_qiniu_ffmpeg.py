"""Mirror miniQ's pinned FFmpeg release, including upstream notices, to Qiniu."""

from __future__ import annotations

import argparse
import hashlib
from pathlib import Path
import re
import tempfile

from upload_qiniu_backgrounds import fetch, publish_with_retry
from upload_qiniu_release import UploadItem, required_env

VERSION = "b6.1.1"
ORIGIN = f"https://github.com/eugeneware/ffmpeg-static/releases/download/{VERSION}"
PREFIX = f"releases/miniq/ffmpeg-static/{VERSION}"
CLIENT = Path(__file__).resolve().parents[3] / "crates/miniq-tools/src/media_binaries.rs"
GPL = "8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903"
NOTICES = {
    "darwin-arm64.LICENSE": "cb48bf09a11f5fb576cddb0431c8f5ed0a60157a9ec942adffc13907cbe083f2",
    "darwin-arm64.README": "05ba4b92c96605434b1aaae3eedf5a2c280c9607bf78ffca9a5b536d9af2dc6a",
    "darwin-x64.LICENSE": "2e1d16c72fd74e12063776371da757322f8b77589386532f4fd8634bde7de1af",
    "darwin-x64.README": "e88a0325f8e5b75210355e37341824f074d3cd82def2125be54c914b62848a36",
    "linux-arm64.LICENSE": GPL,
    "linux-arm64.README": "d6777d2fd276b23f0ac6666fa619e88ffe4826521881c7ff83836e30cb4acec2",
    "linux-x64.LICENSE": GPL,
    "linux-x64.README": "72f4b1b06d419d22ace6e7cc75f06826f90737345aa0b1736158929f4aacc537",
    "win32-x64.LICENSE": GPL,
    "win32-x64.README": "a636a7183c58006351acbaf35303c0ed85c6e1320fd4e80de453ba6157de6311",
}


def manifest(domain: str) -> dict[str, str]:
    # Use the same binary pins as the installer; refuse a partial platform set.
    client = CLIENT.read_text(encoding="utf-8")
    if f'"{domain}/{PREFIX}"' not in client or f'"{ORIGIN}"' not in client:
        raise ValueError("FFmpeg release URLs disagree with the miniQ client")
    archives = dict(re.findall(
        r'archive_name:\s*"(ff(?:mpeg|probe)-[a-z0-9-]+\.gz)",\s*sha256:\s*"([a-f0-9]{64})"',
        client,
    ))
    expected = {f"{tool}-{Path(name).stem}.gz" for name in NOTICES for tool in ("ffmpeg", "ffprobe")}
    if archives.keys() != expected:
        raise ValueError("FFmpeg archive list does not match the pinned platforms")
    return {**NOTICES, **archives}


def verified_download(url: str, digest: str) -> bytes:
    data = fetch(url)
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"SHA-256 mismatch: {url}")
    return data


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--verify-only", action="store_true")
    args = parser.parse_args()
    domain = required_env("QINIU_DOMAIN").rstrip("/")
    assets = manifest(domain)
    if not args.verify_only:
        credentials = (required_env("QINIU_BUCKET"), required_env("QINIU_ACCESS_KEY"), required_env("QINIU_SECRET_KEY"))
        with tempfile.TemporaryDirectory() as directory:
            items = []
            for name, digest in assets.items():
                path = Path(directory) / name
                path.write_bytes(verified_download(f"{ORIGIN}/{name}", digest))
                items.append(UploadItem(path, f"{PREFIX}/{name}"))
            publish_with_retry(items, *credentials)
    for name, digest in assets.items():
        url = f"{domain}/{PREFIX}/{name}"
        verified_download(url, digest)
        print(f"verified {url}")


if __name__ == "__main__":
    main()
