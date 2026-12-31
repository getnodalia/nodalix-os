"""Download historical Nodalix releases for the disposable migration tests."""
import hashlib
from pathlib import Path
import subprocess
import tempfile


def _download(url, destination):
    # Let curl back off exponentially (1, 2, 4, 8, 16 seconds) on transient
    # failures. A 404 must still fail immediately. A regular output file lets
    # curl discard partial bytes before retrying instead of appending to a pipe.
    subprocess.run([
        'curl', '--disable', '--fail', '--location', '--globoff',
        '--proto', '=https,http', '--proto-redir', '=https',
        '--retry', '5', '--retry-max-time', '120', '--retry-connrefused',
        '--connect-timeout', '20', '--max-time', '180',
        '--silent', '--show-error', '--user-agent', 'Nodalix-upgrade-tests',
        '--output', str(destination), '--url', url,
    ], check=True)


def fetch(url):
    """Return a small manifest after a successful transfer."""
    with tempfile.TemporaryDirectory() as temp:
        path = Path(temp) / 'manifest.json'
        _download(url, path)
        return path.read_bytes()


def fetch_package(folder, component, url):
    """Publish a verified package on the same filesystem as the baseline."""
    name = component['asset']
    if not name or name in ('.', '..') or Path(name).name != name or '\\' in name:
        raise ValueError('Unsafe asset filename')
    destination = folder / name

    def verify(path):
        with path.open('rb') as stream:
            if hashlib.file_digest(stream, 'sha256').hexdigest() != component['sha256']:
                raise ValueError('Baseline checksum mismatch: ' + str(destination))

    if destination.is_symlink():
        raise ValueError('Unexpected baseline symlink: ' + str(destination))
    if destination.exists():
        if not destination.is_file():
            raise ValueError('Expected a regular package: ' + str(destination))
        verify(destination)
        return
    with tempfile.TemporaryDirectory(dir=folder) as temp:
        stage = Path(temp) / 'download'
        _download(url, stage)
        verify(stage)
        stage.replace(destination)
