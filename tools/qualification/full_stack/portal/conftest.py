import json
import os
from pathlib import Path
import re

import pytest
from playwright.sync_api import Error, sync_playwright

from evidence import trace_actions


@pytest.fixture(scope="session")
def work():
    value = os.environ.get("FULL_STACK_WORK")
    if not value:
        pytest.fail("Run the portal suite through tools/qualification/full_stack/run.sh portal", pytrace=False)
    return Path(value)


@pytest.fixture(scope="session")
def origin(work):
    return json.loads((work / "portal-extra.json").read_text())["OTERYN_PUBLIC_ORIGIN"]


@pytest.fixture(scope="session")
def account_a(work):
    return json.loads((work / "identity.json").read_text())["accounts"][0]


@pytest.fixture(scope="session")
def browser():
    with sync_playwright() as playwright:
        chromium = playwright.chromium.launch(
            executable_path=os.environ.get("FULL_STACK_CHROMIUM_EXECUTABLE"),
        )
        yield chromium
        chromium.close()


@pytest.hookimpl(wrapper=True)
def pytest_runtest_makereport(item, call):
    report = yield
    if report.when in ("setup", "call") and report.failed:
        item.full_stack_failed = True
    return report


@pytest.fixture
def page(browser, origin, work, request):
    # All pages and generated credentials stay on this disposable loopback origin.
    context = browser.new_context(base_url=origin, ignore_https_errors=True, locale="en-US")
    context.route(
        "**/*",
        lambda route: route.continue_() if route.request.url.startswith(origin + "/") else route.abort(),
    )
    context.tracing.start(screenshots=False, snapshots=False, sources=False)
    page = context.new_page()
    page.set_default_timeout(15_000)
    yield page
    try:
        if not getattr(request.node, "full_stack_failed", False):
            context.tracing.stop()
            return
        evidence = work / "browser-evidence"
        evidence.mkdir(exist_ok=True)
        name = request.node.name
        raw = work / f"{name}-private.zip"
        context.tracing.stop(path=raw)
        trace_actions(raw, evidence / f"{name}-trace.zip")
        try:
            page.screenshot(
                path=evidence / f"{name}.png",
                mask=[
                    page.locator("input, textarea, [href*='token=']"),
                    page.get_by_text(re.compile(r"[\w.+-]+@[\w.-]+\.[\w]+")),
                ],
                timeout=3_000,
            )
        except Error:
            # A closed or crashed page can still have an action trace.
            pass
    finally:
        context.close()
