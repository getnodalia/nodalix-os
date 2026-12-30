"""Release channels accepted by the image builder and the offline payload verifier."""
import re


def iso_channel(version: str) -> str:
    if re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", version):
        return "stable"
    if version == "0.8.0-beta.1":
        return "beta"
    raise ValueError(f"Unsupported installable release: {version}")


def verify_release(manifest: dict, version: str) -> None:
    if manifest["version"] != version:
        raise ValueError(f"Manifest version {manifest['version']} does not match VERSION {version}")
    if manifest["channel"] != iso_channel(version):
        raise ValueError(f"Unexpected manifest channel for {version}")
