"""Release channels accepted by the image builder and the offline payload verifier."""
import re


def iso_channel(version: str) -> str:
    if re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", version):
        return "stable"
    if version in {"0.8.0-beta.1", "0.8.0-beta.2", "0.8.0-beta.3", "0.8.0-beta.4", "0.8.0-beta.5"}:
        return "beta"
    raise ValueError(f"Unsupported installable release: {version}")


def session_component(manifest: dict, version: str) -> dict:
    rows = [item for item in manifest["components"]
            if item.get("package") == "nodalix-session" or item.get("id") == "native-session"]
    if len(rows) == 1:
        row = rows[0]
        if (row.get("package") == "nodalix-session" and row.get("id") == "native-session"
                and row.get("required") is True and row.get("restart") == "system"
                and row.get("version") == version and manifest.get("version") == version
                and re.fullmatch(r"nodalix-session-" + re.escape(version.replace("-", ""))
                                 + r"-[0-9]+(?:[.][0-9]+)?-x86_64[.]pkg[.]tar[.]zst", row.get("asset", ""))):
            return row
    raise ValueError("Unsupported native session package for " + version)


def verify_release(manifest: dict, version: str) -> None:
    if manifest["version"] != version:
        raise ValueError(f"Manifest version {manifest['version']} does not match VERSION {version}")
    if manifest["channel"] != iso_channel(version):
        raise ValueError(f"Unexpected manifest channel for {version}")
    # The update-only beta also builds an installation candidate in CI.
    # An old ISO payload relabelled as a newer beta is not a valid candidate.
    if version in {"0.8.0-beta.2", "0.8.0-beta.3", "0.8.0-beta.4", "0.8.0-beta.5"}:
        session_component(manifest, version)
