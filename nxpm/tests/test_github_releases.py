"""A release is read from GitHub's web pages first, which have no hourly request limit."""

from urllib.parse import urlparse

import pytest

from nxpm.errors import NxpmError
from nxpm.github_releases import parse_assets, release_payload


def is_api(url):
    """Whether ``url`` is a request to GitHub's REST API (by host, not by substring)."""
    return urlparse(url).hostname == "api.github.com"


DIGEST = "ab" * 32
PAGE = (
    '<li><a href="/getnodalia/brujula/releases/download/v0.3.0/Brujula-0.3.0-x86_64.AppImage" rel="nofollow">'
    f"Brujula-0.3.0-x86_64.AppImage</a><span>sha256:{DIGEST}</span></li>"
    '<li><a href="/getnodalia/brujula/releases/download/v0.3.0/SHA256SUMS" rel="nofollow">SHA256SUMS</a></li>'
    '<li><a href="/getnodalia/brujula/archive/refs/tags/v0.3.0.zip">Source code (zip)</a></li>'
)


class Response:
    def __init__(self, body=b"", url=""):
        self.body = body
        self.url = url

    def geturl(self):
        return self.url

    def read(self, limit=-1):
        return self.body if limit < 0 else self.body[:limit]

    def __enter__(self):
        return self

    def __exit__(self, *_args):
        return False


class Site:
    """A GitHub whose pages answer; the API is counted so tests can say it was not used."""

    def __init__(self, page=PAGE, latest="https://github.com/getnodalia/brujula/releases/tag/v0.3.0"):
        self.page = page
        self.latest = latest
        self.calls = []

    def open(self, request, timeout=30):
        url = request.full_url
        self.calls.append(url)
        if url.endswith("/releases/latest") and not is_api(url):
            return Response(b"<html>big page</html>", self.latest)
        if "/releases/expanded_assets/" in url:
            return Response(self.page.encode())
        if is_api(url):
            return Response(
                b'{"tag_name": "v9.9.9", "assets": [{"name": "A.AppImage",'
                b' "browser_download_url": "https://github.com/getnodalia/brujula/releases/download/v9.9.9/A.AppImage"}]}'
            )
        raise OSError("not found")

    def api_calls(self):
        return [url for url in self.calls if is_api(url)]


def test_latest_release_comes_from_the_pages_without_the_api():
    site = Site()
    payload = release_payload("getnodalia/brujula", "latest", site)
    assert payload["tag_name"] == "v0.3.0"
    assert [a["name"] for a in payload["assets"]] == ["Brujula-0.3.0-x86_64.AppImage", "SHA256SUMS"]
    first = payload["assets"][0]
    assert first["browser_download_url"] == (
        "https://github.com/getnodalia/brujula/releases/download/v0.3.0/Brujula-0.3.0-x86_64.AppImage"
    )
    assert first["digest"] == f"sha256:{DIGEST}"
    assert site.api_calls() == []


def test_a_named_tag_skips_the_redirect():
    site = Site()
    assert release_payload("getnodalia/brujula", "v0.3.0", site)["tag_name"] == "v0.3.0"
    assert not any(url.endswith("/releases/latest") for url in site.calls)
    assert site.api_calls() == []


def test_only_the_tag_is_looked_up_when_files_are_not_needed():
    site = Site()
    payload = release_payload("getnodalia/brujula", "latest", site, assets=False)
    assert payload == {"tag_name": "v0.3.0", "assets": []}
    assert not any("expanded_assets" in url for url in site.calls)


@pytest.mark.parametrize(
    "site",
    [
        # GitHub sent a page that is not the list of files.
        Site(page="<html>sign in</html>"),
        # `latest` went to the list of releases: there is no release.
        Site(latest="https://github.com/getnodalia/brujula/releases"),
        # A redirect to another host.
        Site(latest="https://evil.example/getnodalia/brujula/releases/tag/v0.3.0"),
        # A tag that is not one.
        Site(latest="https://github.com/getnodalia/brujula/releases/tag/v1%2F..%2F..%2Fx"),
    ],
)
def test_an_unreadable_page_falls_back_to_the_api(site):
    payload = release_payload("getnodalia/brujula", "latest", site)
    assert payload["tag_name"] == "v9.9.9"
    assert len(site.api_calls()) == 1


def test_when_nothing_answers_the_error_says_so():
    class Offline:
        def open(self, *_args, **_kwargs):
            raise OSError("no network")

    with pytest.raises(NxpmError) as error:
        release_payload("getnodalia/brujula", "latest", Offline())
    assert error.value.code == "failed"


def test_a_repository_name_is_checked():
    with pytest.raises(NxpmError) as error:
        release_payload("getnodalia/brujula/../x", "latest", Site())
    assert error.value.code == "invalid-input"


def test_file_names_that_are_not_plain_are_left_out():
    html = (
        '<a href="/o/r/releases/download/v1/good.AppImage">x</a>'
        '<a href="/o/r/releases/download/v1/a%2Fb.AppImage">x</a>'
        '<a href="/o/r/releases/download/v1/%00bad">x</a>'
        '<a href="/o/r/releases/download/v1/good.AppImage">dup</a>'
    )
    assert [a["name"] for a in parse_assets(html, "o/r", "v1")] == ["good.AppImage"]


def test_an_empty_list_of_releases_is_believed_when_the_api_does_not_answer():
    class RateLimited(Site):
        def open(self, request, timeout=30):
            if is_api(request.full_url):
                raise OSError("rate limited")
            return super().open(request, timeout)

    site = RateLimited(latest="https://github.com/getnodalia/brujula/releases")
    with pytest.raises(NxpmError) as told:
        release_payload("getnodalia/brujula", "latest", site)
    assert told.value.code == "not-found"
