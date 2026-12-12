#!/usr/bin/env python3
"""Playwright browser opener for the seeded native OAuth qualification account."""

import os
import re
import sys
from urllib.parse import parse_qs, urlsplit

from playwright.sync_api import Error, sync_playwright


def origin(url):
    return (url.scheme, url.hostname, url.port)


def authorize(authorize_url):
    portal = urlsplit(authorize_url)
    query = parse_qs(portal.query)
    (redirect_uri,) = query["redirect_uri"]
    (state,) = query["state"]
    redirect = urlsplit(redirect_uri)
    if (
        portal.username is not None
        or not portal.hostname
        or (
            portal.scheme != "https"
            and (portal.scheme, portal.hostname)
            not in {("http", "127.0.0.1"), ("http", "localhost"), ("http", "::1")}
        )
        or redirect.scheme != "http"
        or redirect.hostname != "127.0.0.1"
        or redirect.username is not None
        or not redirect.port
        or redirect.path != "/callback"
        or redirect.query
        or redirect.fragment
    ):
        raise ValueError("invalid authorization or redirect URL")

    def is_callback(value):
        url = urlsplit(value)
        return origin(url) == origin(redirect) and url.path == redirect.path

    def portal_form(page, submit):
        action = submit.evaluate(
            "button => button.hasAttribute('formaction') ? button.formAction : button.form.action"
        )
        if origin(urlsplit(page.url)) != origin(portal) or origin(
            urlsplit(action)
        ) != origin(portal):
            raise ValueError("form is outside the authorization origin")

    with sync_playwright() as playwright:
        pin = os.environ.get("FULL_STACK_BROWSER_PIN")
        flags = []
        if pin is not None:
            if portal.scheme != "https" or portal.hostname != "localhost" or not re.fullmatch(r"[A-Za-z0-9+/]{43}=", pin):
                raise ValueError("invalid loopback browser certificate pin")
            flags.append(f"--ignore-certificate-errors-spki-list={pin}")
        browser = playwright.chromium.launch(headless=True, args=flags)
        page = browser.new_page()
        page.set_default_timeout(30_000)
        login = page.locator(
            'form:has(input[name="email"]):has(input[name="password"])'
        )
        approve = page.locator(
            'button[name="decision"][value="approve"], input[name="decision"][value="approve"]'
        )

        # Listen before the first navigation so a consent-free callback is also observed.
        with page.expect_response(
            lambda response: (
                response.request.method == "GET" and is_callback(response.url)
            ),
            timeout=60_000,
        ) as callback:
            page.goto(authorize_url, wait_until="domcontentloaded")
            if not is_callback(page.url) and login.is_visible():
                submit = login.locator(
                    'button[type="submit"], button:not([type]), input[type="submit"]'
                )
                portal_form(page, submit)
                login.locator('input[name="email"]').fill(
                    os.environ["FSE2E_ACCOUNT_EMAIL"]
                )
                login.locator('input[name="password"]').fill(
                    os.environ["FSE2E_ACCOUNT_PASSWORD"]
                )
                submit.click()
                page.wait_for_load_state("domcontentloaded")
                # Some login pages land on the account page instead of resuming authorize.
                if not is_callback(page.url) and not approve.is_visible():
                    page.goto(authorize_url, wait_until="domcontentloaded")
            if not is_callback(page.url):
                approve.wait_for(state="visible")
                portal_form(page, approve)
                approve.click()

        response = callback.value
        returned = parse_qs(urlsplit(response.url).query)
        if (
            response.status != 200
            or returned.get("state") != [state]
            or not returned.get("code")
        ):
            raise ValueError("authorization callback refused")
        response.body()
        browser.close()


def main():
    try:
        if len(sys.argv) != 2 or not all(
            os.environ.get(key)
            for key in ("FSE2E_ACCOUNT_EMAIL", "FSE2E_ACCOUNT_PASSWORD")
        ):
            return 2
        authorize(sys.argv[1])
    except (Error, KeyError, OSError, ValueError):
        # Playwright errors can include form input and callback URLs.
        print("Native OAuth browser flow failed.", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
