"""Exercise real browser forms, cookies, and the Platform verification worker."""
import json
import re
import ssl
import time
from http.client import HTTPSConnection
from urllib.parse import urlsplit

import pytest
from playwright.sync_api import expect

from evidence import verification_link


def sign_in(page, email, password):
    page.goto("/en/login")
    form = page.locator('main form[action="/en/login"]')
    form.locator('[name="email"]').fill(email)
    form.locator('[name="password"]').fill(password)
    # This click submits the rendered _csrf field and browser Origin.
    form.locator('button[type="submit"]').click()
    expect(page).not_to_have_url(re.compile(r"/en/login$"))
    expect(page.locator('main [role="alert"]')).to_have_count(0)


def account_page(page):
    response = page.goto("/account")
    assert response and response.status == 200
    expect(page.locator("main[data-account-overview]")).to_be_visible()


def test_account_create(page, work, origin):
    signup = json.loads((work / "new-account.json").read_text())
    email, password = signup["email"], signup["password"]
    response = page.goto("/en/register")
    assert response and response.status == 200, (
        "Platform testing registration is unavailable. Check its registration policy, "
        "published legal documents and worker SMTP configuration."
    )
    form = page.locator('main form[action="/en/register"]')
    if not form.count():
        pytest.fail("Platform testing registration form is missing. Check signup availability and worker SMTP configuration.")
    form.locator('[name="email"]').fill(email)
    form.locator('[name="password"]').fill(password)
    form.locator('[name="password_confirmation"]').fill(password)
    form.locator('[name="terms"]').check()
    form.locator('[name="privacy"]').check()
    form.locator('button[type="submit"]').click()
    expect(page).to_have_url(origin + "/en/register/check-inbox", timeout=90_000)

    deadline = time.monotonic() + 60
    while not (link := verification_link(work / "mail.jsonl", email, origin)):
        if time.monotonic() >= deadline:
            pytest.fail("Platform testing worker delivered no verification link to the loopback TLS SMTP mailbox.")
        time.sleep(0.2)

    page.goto(link)
    verify = page.locator('main form[action*="/verify-email"]')
    verify.locator('button[type="submit"]').click()
    expect(page.get_by_role("status")).to_have_text("Your e-mail has been verified.")
    sign_in(page, email, password)
    account_page(page)


def test_login_logout(page, account_a, origin):
    sign_in(page, account_a["email"], account_a["password"])
    account_page(page)
    page.goto("/en/")
    menu = page.locator("#portal-menu-toggle")
    if menu.is_visible():
        menu.click()
    logout = page.locator('form[action="/en/logout"]:visible')
    if not logout.count():
        page.locator("[data-account-link]:visible").click()
    with page.expect_response(
        lambda reply: reply.url == origin + "/en/logout" and reply.request.method == "POST",
    ) as result:
        logout.locator('button[type="submit"]').click()
    assert 200 <= result.value.status < 400
    page.goto("/account")
    expect(page).to_have_url(origin + "/en/login")
    expect(page.locator("main[data-account-overview]")).to_have_count(0)


def test_store_off(page, account_a, origin, work):
    sign_in(page, account_a["email"], account_a["password"])
    account_page(page)
    page.goto("/en/")
    store = page.locator('a[href*="/store"]').or_(page.get_by_role("link", name="Store", exact=True))
    targets = store.evaluate_all("(links) => [...new Set(links.map(link => link.href))]")
    if not targets:
        expect(store).to_have_count(0)
    for target in targets:
        assert target.startswith(origin + "/"), "Store entry leaves the test Portal"
        response = page.request.get(target, max_redirects=0)
        assert response.status in (403, 404, 410, 503)

    # The public Shop can still be a static preview. Qualify the actual Store
    # purchase flag using the harness's purpose-specific mTLS identity.
    report = json.loads((work / "portal-report.json").read_text())
    internal = urlsplit(report["baseUrls"]["internal"])
    assert internal.scheme == "https" and internal.hostname == "127.0.0.1" and internal.port
    identity = report["clients"]["store"]
    tls = ssl.create_default_context(cafile=report["caFile"])
    tls.load_cert_chain(identity["cert"], identity["key"])
    connection = HTTPSConnection(internal.hostname, internal.port, context=tls, timeout=10)
    try:
        connection.request(
            "POST", "/internal/v1/products-entitlements/store/purchases",
            body="{}", headers={"Content-Type": "application/json"},
        )
        refused = connection.getresponse()
        assert refused.status == 503
        assert refused.read() == b""
    finally:
        connection.close()
