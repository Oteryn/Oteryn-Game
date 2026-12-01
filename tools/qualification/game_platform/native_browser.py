#!/usr/bin/env python3
"""Drive the real Platform forms for a URL produced by the native client."""
from http.client import HTTPConnection
import json
from pathlib import Path
import re
import sys
from urllib.parse import parse_qsl, urlencode, urlsplit


def authorization(origin, url):
    request = urlsplit(url)
    pairs = parse_qsl(request.query, strict_parsing=True)
    fields = dict(pairs)
    redirect = urlsplit(fields["redirect_uri"])
    if (f"{request.scheme}://{request.netloc}" != origin
            or request.path != "/oauth/authorize" or request.fragment
            or len(fields) != len(pairs)
            or redirect.scheme != "http" or redirect.hostname != "127.0.0.1"
            or redirect.netloc != f"127.0.0.1:{redirect.port}"
            or not redirect.port or redirect.path != "/callback"
            or redirect.query or redirect.fragment or not fields["state"]):
        raise ValueError("authorization_url_invalid")
    return fields


def callback(fields, location):
    redirect = urlsplit(location)
    pairs = parse_qsl(redirect.query, strict_parsing=True)
    values = dict(pairs)
    if (redirect._replace(query="").geturl() != fields["redirect_uri"]
            or len(pairs) != 2 or values.get("state") != fields["state"]
            or not values.get("code")):
        raise ValueError("callback_invalid")
    return location


def csrf(body):
    token = re.search(r'name="_csrf" value="([0-9a-fA-F]{64})"', body)
    if token is None:
        raise ValueError("csrf_form_missing")
    return token[1]


def sign_in(work, url):
    origin = json.loads((work / "portal-report.json").read_text())["baseUrls"]["public"].rstrip("/")
    account = json.loads((work / "identity.json").read_text())["accounts"][2]
    phase = "authorization_url"
    try:
        fields = authorization(origin, url)
        platform = urlsplit(origin)
        if platform.scheme != "http" or platform.hostname != "127.0.0.1":
            raise ValueError("platform_origin_invalid")
        cookie = None

        def request(path, expected, form=None):
            nonlocal cookie
            headers = {"Accept": "text/html", "Accept-Language": "en"}
            if cookie:
                headers["Cookie"] = cookie
            if form is not None:
                headers.update({"Origin": origin, "Content-Type": "application/x-www-form-urlencoded"})
            connection = HTTPConnection(platform.hostname, platform.port, timeout=5)
            try:
                connection.request("GET" if form is None else "POST", path,
                                        None if form is None else urlencode(form), headers)
                response = connection.getresponse()
                if response.status != expected:
                    raise ValueError("unexpected_http_status")
                for name, value in response.getheaders():
                    if name.lower() == "set-cookie" and value.startswith("__Host-oteryn_session="):
                        cookie = value.split(";", 1)[0]
                return response.read().decode(), response.getheader("Location", "")
            finally:
                connection.close()

        phase = "login_form"
        token = csrf(request("/en/login", 200)[0])
        phase = "password_login"
        request("/en/login", 302, {"email": account["email"], "password": account["password"], "_csrf": token})
        phase = "consent_form"
        token = csrf(request("/oauth/authorize?" + urlsplit(url).query, 200)[0])
        phase = "consent_submit"
        _, redirect = request("/oauth/authorize", 302, {**fields, "_csrf": token, "decision": "approve"})
        phase = "native_callback"
        location = urlsplit(callback(fields, redirect))
        connection = HTTPConnection(location.hostname, location.port, timeout=5)
        try:
            connection.request("GET", location.path + "?" + location.query)
            if connection.getresponse().status != 200:
                raise ValueError("callback_refused")
        finally:
            connection.close()
    except (OSError, KeyError, ValueError) as error:
        raise ValueError(phase) from error


if __name__ == "__main__":
    try:
        sign_in(Path(sys.argv[1]), sys.stdin.readline().strip())
    except (OSError, ValueError, KeyError, IndexError) as error:
        # Exception chains may contain URLs, credentials or form values.
        reason = str(error)
        if reason not in {"authorization_url", "login_form", "password_login",
                          "consent_form", "consent_submit", "native_callback"}:
            reason = "browser_configuration"
        print(f"GAME_PLATFORM_EVIDENCE flow=native_entry step=browser result=FAIL cause={reason} root=browser", flush=True)
        sys.exit(1)
