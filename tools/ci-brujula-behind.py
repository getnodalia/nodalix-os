#!/usr/bin/env python3
"""Say whether the signed [nodalix] repository is behind the latest stable Brújula release.

Cheap enough to run often: it reads only the signed database, never the packages. Writes
`behind=true|false` to GITHUB_OUTPUT.
"""
from __future__ import annotations

import importlib.util
import os
from pathlib import Path
import tempfile

TOOLS = Path(__file__).resolve().parent


def load(name: str, filename: str):
    spec = importlib.util.spec_from_file_location(name, TOOLS / filename)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


sync = load("sync_brujula", "sync-brujula-release.py")
repository = load("signed_repository", "ci-fetch-signed-repo.py")


def published_version() -> str:
    """The pkgver of Brújula in the published database, after checking its signature."""
    with tempfile.TemporaryDirectory(prefix="nodalix-db-") as directory:
        work = Path(directory)
        os.chmod(work, 0o700)
        env = {**os.environ, "GNUPGHOME": directory}
        repository.gpg(["--import", str(repository.PUBLIC_KEY)], env)
        database = work / "nodalix.db"
        signature = work / "nodalix.db.sig"
        repository.fetch("nodalix.db", database, 8 * 1024 * 1024, work)
        repository.fetch("nodalix.db.sig", signature, 32768, work)
        # Only the pinned key was imported, so a good signature is a Nodalix signature.
        repository.gpg(["--verify", str(signature), str(database)], env)
        entries = repository.parse_database(database.read_bytes())
    row = next(entry for entry in entries if entry["name"] == "nodalix-brujula")
    return str(row["version"]).rsplit("-", 1)[0]


def is_behind(published: str, latest: str) -> bool:
    return sync.version_key(latest) > sync.version_key(published)


def main() -> None:
    tag, _ = sync.latest_release()
    published = published_version()
    behind = is_behind(published, tag)
    print(f"Published Brújula {published}, latest release {tag}: {'behind' if behind else 'current'}")
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            output.write(f"behind={str(behind).lower()}\n")


if __name__ == "__main__":
    main()
