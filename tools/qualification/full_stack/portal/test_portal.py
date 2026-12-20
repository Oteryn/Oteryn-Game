"""Exercise real browser forms, cookies, and the Platform verification worker."""
import base64
import hashlib
import json
import os
import re
import secrets
import ssl
import subprocess
import time
from http.client import HTTPSConnection
from urllib.parse import parse_qs, urlencode, urlsplit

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
    verify.locator('[name="password"]').fill(password)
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

    # Follow the same Shop link the signed-in Coin holder sees.
    preview_path = "/static/thais/shop-en.html"
    shop = page.locator("header a.om-shop")
    expect(shop).to_have_attribute("href", preview_path)
    with page.expect_response(origin + preview_path) as landing:
        shop.click()
    assert landing.value.status == 200
    preview = page.locator("main")
    expect(preview.get_by_role("heading", name="Oteryn Shop", exact=True)).to_be_visible()
    expect(preview.get_by_role("status")).to_have_text(
        "The shop is currently closed. Purchases and coin top-ups are temporarily unavailable."
    )
    expect(preview.locator('form, button, a:not([href="/en/login"]):not([href="/en/help"])')).to_have_count(0)

    checkout = page.goto("/en/panel/payments/coin-checkout")
    assert checkout and checkout.status == 503
    expect(page.locator('main form[method="post"], main a[href*="checkout"], main a[href*="/shop/coins"]')).to_have_count(0)
    for path in ("/en/shop", "/en/shop/coins"):
        assert page.request.get(path, max_redirects=0).status == 404
        assert page.request.post(path, max_redirects=0).status in (403, 404, 405, 410, 503)

    order = page.request.post(
        "/api/v1/native-account/coin-purchases/orders",
        data={
            "version": 1,
            "request_id": "019a0000-0000-7000-8000-0000000c1301",
            "package_id": "019a0000-0000-7000-8000-0000000c1302",
            "quote_id": "019a0000-0000-7000-8000-0000000c1303",
            "character_id": None,
        },
        max_redirects=0,
    )
    assert order.status == 503
    assert order.body() == b""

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


def test_native_game_ticket(page, origin, work):
    identity = json.loads((work / "identity.json").read_text())
    account = identity["accounts"][1]
    sign_in(page, account["email"], account["password"])
    verifier = secrets.token_urlsafe(48)
    challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
    state = secrets.token_urlsafe(32)
    callback = f"http://127.0.0.1:{urlsplit(origin).port}/callback"
    query = urlencode({
        "response_type": "code", "client_id": identity["client"], "redirect_uri": callback,
        "scope": "game:ticket", "state": state, "code_challenge": challenge,
        "code_challenge_method": "S256",
    })
    authorize_path = "/oauth/authorize"
    request_path = authorize_path + "?" + query
    authorized = page.request.get(request_path, max_redirects=0)
    if authorized.status == 200:
        page.goto(request_path)
        with page.expect_response(
            lambda reply: urlsplit(reply.url).path == authorize_path and reply.request.method == "POST",
        ) as approved:
            page.locator('button[name="decision"][value="approve"], input[name="decision"][value="approve"]').click()
        authorized = approved.value
    assert authorized.status in (302, 303)
    target = authorized.headers.get("location", "")
    if not target.startswith(callback + "?"):
        pytest.fail("Portal did not redirect to the registered loopback client")
    fields = parse_qs(urlsplit(target).query)
    if fields.get("state") != [state] or len(fields.get("code", [])) != 1:
        pytest.fail("Portal callback did not contain the expected OAuth state and code")
    token = page.request.post("/oauth/token", form={
        "grant_type": "authorization_code", "client_id": identity["client"], "redirect_uri": callback,
        "code": fields["code"][0], "code_verifier": verifier,
    })
    assert token.ok, f"Portal OAuth exchange returned {token.status}"
    access_token = token.json().get("access_token")
    if not isinstance(access_token, str) or not access_token:
        pytest.fail("Portal OAuth exchange did not issue an access token")
    request = page.request.post("/api/v1/game-auth/tickets",
                                headers={"Authorization": f"Bearer {access_token}"},
                                data={"protocol_version": 1})
    assert request.ok, f"Portal ticket issuance returned {request.status}"
    reply = request.json()
    if (reply.get("protocol_version") != 1 or not reply.get("ticket")
            or not isinstance(reply.get("expires_in"), int) or reply["expires_in"] <= 0):
        pytest.fail("Portal did not return a usable Game ticket")


def wait_for_page(page, path, ready, description):
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline:
        response = page.goto(path, wait_until="domcontentloaded", timeout=15_000)
        if response and response.ok and ready.is_visible():
            return
        time.sleep(0.5)
    pytest.fail(f"Timed out waiting for {description} on {path}")


def portal_read(work, query, **variables):
    report = json.loads((work / "portal-report.json").read_text())
    database = report["database"]
    assert re.fullmatch(r"portal_e2e_[0-9a-f]{12}", database)
    bindings = [argument for name, value in variables.items() for argument in ("-v", f"{name}={value}")]
    result = subprocess.run(
        ["docker", "exec", "-i", os.environ["FULL_STACK_PORTAL_PG_CONTAINER"],
         "psql", "-XqAt", "-U", "game_platform_admin", "-d", database, "-v", "ON_ERROR_STOP=1", *bindings],
        input=f"BEGIN READ ONLY;\n{query}\nCOMMIT;\n",
        capture_output=True, text=True, check=True, timeout=10,
    )
    return result.stdout.strip()


def coin_balance(work, owner):
    # The Shop and its balance page are off. Read the committed ledger sums
    # that Portal's wallet::view reports.
    balance = portal_read(work, """
        SELECT COALESCE(sum(available_delta), 0), COALESCE(sum(reserved_delta), 0)
          FROM wallet_entries WHERE account_id = :'owner'::uuid;
        """, owner=owner)
    return tuple(map(int, balance.split("|")))


def service_form(page, action):
    return page.locator("main form").filter(has=page.locator(f'input[name="action"][value="{action}"]'))


def submit_service(page, form, services_url):
    form.locator('[name="confirm"]').check()
    with page.expect_response(lambda reply: reply.url == services_url and reply.request.method == "POST") as pending:
        form.locator('button[type="submit"]').click()
    assert pending.value.status == 202
    expect(page.get_by_role("heading", name="Request recorded")).to_be_visible()


def confirm_current_password(page, password):
    page.goto("/en/account/sudo")
    sudo_url = page.url
    sudo = page.locator('main form[method="post"]').filter(has=page.locator('input[name="current_password"]'))
    sudo.locator('[name="current_password"]').fill(password)
    with page.expect_response(lambda reply: reply.url == sudo_url and reply.request.method == "POST") as result:
        sudo.locator('button[type="submit"]').click()
    assert result.value.status == 302
    assert result.value.headers["location"] == "/en/account/security"
    expect(page).to_have_url(re.compile(r"/en/password/change$"))


def open_character_services(page, account_a, original):
    sign_in(page, account_a["email"], account_a["password"])
    confirm_current_password(page, account_a["password"])

    roster = page.locator('main[data-account-overview] section[aria-labelledby="characters"]')
    old_name = roster.get_by_role("heading", name=original, exact=True)
    services = roster.get_by_role("link", name="Character services", exact=True)
    wait_for_page(page, "/account", services, "the Game character and its service projection")
    expect(old_name).to_be_visible()
    services.click()
    return page.url, roster, old_name


def test_character_services_rename_refusal(page, account_a, work):
    original = (work / "character-name").read_text().strip()
    renamed = "Qualification Renamed"
    report = json.loads((work / "portal-report.json").read_text())
    fixture = report["seed"]["characterServiceCredit"]
    env = json.loads((work / "portal-extra.json").read_text())
    price = int(env["OTERYN_CHARACTER_RENAME_PRICE"])
    owner = account_a["accountId"]

    services_url, roster, old_name = open_character_services(page, account_a, original)
    new_name = roster.get_by_role("heading", name=renamed, exact=True)

    rename = service_form(page, "rename")
    wait_for_page(page, services_url, rename, "the rename form")
    before = coin_balance(work, owner)
    assert before == (fixture["amount"], 0)
    assert 0 < price <= before[0]
    expect(rename.locator('[name="accepted_price"]')).to_have_value(str(price))
    rename.locator('[name="requested_name"]').fill(renamed)
    submit_service(page, rename, services_url)
    operation = page.locator("main > p").inner_text()

    refused = page.locator('section[aria-labelledby="history"]').get_by_role(
        "listitem", name=f"{operation}: Refused by the game", exact=True,
    )
    released = refused.get_by_text(f"Coins released back to the wallet · {price} coins", exact=True)
    wait_for_page(page, services_url, released, "Game's rename refusal and Wallet release")
    expect(refused.get_by_text("Rename character", exact=True)).to_be_visible()
    # The history uses the same copy for several refusal codes.
    assert portal_read(work, """
        SELECT receipt_json::jsonb->>'result_code'
          FROM character_commands
         WHERE id = :'operation'::uuid AND account_id = :'owner'::uuid AND state = 'TERMINAL';
        """, operation=operation, owner=owner) == "CHAR_CMD_UNSUPPORTED"
    assert coin_balance(work, owner) == before
    wait_for_page(page, "/account", old_name, "the original character name after the refused rename")
    expect(new_name).to_have_count(0)


@pytest.mark.xfail(
    strict=True,
    reason="DELFIX-1: the /account roster never shows the restored never-admitted character as Available; Game exports it AVAILABLE (account_characters_projection.rs:32)",
)
def test_character_services_delete_restore(page, account_a, work):
    original = (work / "character-name").read_text().strip()
    services_url, roster, old_name = open_character_services(page, account_a, original)
    owner = account_a["accountId"]
    before = coin_balance(work, owner)

    schedule = service_form(page, "schedule")
    wait_for_page(page, services_url, schedule, "the deletion form")
    submit_service(page, schedule, services_url)
    pending = page.get_by_role("status").filter(has_text="Deletion is scheduled in the game")
    wait_for_page(page, services_url, pending, "Game's scheduled-deletion state")
    expect(pending).to_have_text("Deletion is scheduled in the game")
    expect(page.get_by_text(re.compile(r"^Game deletion deadline: .+"))).to_be_visible()

    cancel = service_form(page, "cancel")
    wait_for_page(page, services_url, cancel, "the restore form within the retention period")
    submit_service(page, cancel, services_url)
    active = page.get_by_role("status").filter(has_text="Active in the latest game state")
    wait_for_page(page, services_url, active, "Game's restored active state")
    expect(pending).to_have_count(0)
    expect(cancel).to_have_count(0)
    restored_row = roster.get_by_role("listitem").filter(
        has=page.get_by_role("heading", name=original, exact=True),
        has_text=re.compile(r"\bAvailable\b"),
    )
    wait_for_page(page, "/account", restored_row, "the restored and available character in the roster")
    expect(old_name).to_be_visible()
    assert coin_balance(work, owner) == before
