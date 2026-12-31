#!/usr/bin/python3
"""Validate every earlier published package set in a disposable Arch container."""
import json, os, shutil, subprocess
from pathlib import Path

from ci_baseline import fetch, fetch_package
from versioning import compare_versions

ROOT = Path(__file__).resolve().parents[1]
REPOSITORY = 'getnodalia/nodalix-os'
RELEASES_FILE = ROOT / 'dist/history-input/releases.json'

def load_releases(path):
    """Load the release index supplied by the authenticated CI runner."""
    releases = json.loads(path.read_text(encoding='utf-8'))
    if not isinstance(releases, list):
        raise ValueError('GitHub releases index must be a JSON list')
    return releases

def main():
    if os.environ.get('NODALIX_CI_CONTAINER') != '1':
        raise SystemExit('Disposable CI container required')
    subprocess.run(['pacman','-Syu','--noconfirm'], check=True)
    subprocess.run(['pacman','-S','--needed','--noconfirm','python','libarchive','git','diffutils','curl'], check=True)
    # The release index is fetched on the GitHub runner with a read-only
    # GITHUB_TOKEN. Do not pass that token into this container: historical
    # upgrades run package hooks and other untrusted executable code.
    releases = load_releases(RELEASES_FILE)
    candidates = ROOT/'dist/packages'
    evidence = ROOT/'dist/history-evidence'
    evidence.mkdir(parents=True, exist_ok=True)
    results = []
    version = (ROOT/'VERSION').read_text().strip()
    for release in reversed(releases):
        tag = release['tag_name']
        if release.get('draft') or compare_versions(tag.removeprefix('v'), '0.1.1') < 0 or compare_versions(tag.removeprefix('v'), version) >= 0:
            continue
        asset = next((a for a in release['assets'] if a['name']=='nodalix-manifest.json'), None)
        if asset is None:
            raise RuntimeError('Published release has no manifest: '+tag)
        manifest = json.loads(fetch(asset['browser_download_url']))
        folder = ROOT/'dist/history-baselines'/tag
        folder.mkdir(parents=True, exist_ok=True)
        urls = {a['name']:a['browser_download_url'] for a in release['assets']}
        for component in manifest['components']:
            fetch_package(folder, component, urls[component['asset']])
        log = evidence/(tag+'.log')
        with log.open('w') as output:
            subprocess.run(['bash',str(ROOT/'tools/test-package-upgrade.sh'),str(folder),str(candidates),version], stdout=output, stderr=subprocess.STDOUT, check=True)
        results.append({'from':tag,'to':version,'result':'passed'})
        (evidence/'results.json').write_text(json.dumps(results,indent=2)+'\n')
        print(tag+' -> '+version+' passed', flush=True)
        shutil.rmtree(folder)
    if not results:
        raise RuntimeError('No published historical release was tested')

if __name__ == '__main__':
    main()
