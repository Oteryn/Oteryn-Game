# Runs the game client without its window against a live server. See ../README.md.
# The context is the directory that build.sh stages: client/, assets/ and the scripts.
FROM python:3.13-slim-bookworm

ENV PLAYWRIGHT_BROWSERS_PATH=/opt/browsers PYTHONDONTWRITEBYTECODE=1
COPY requirements.txt /tmp/requirements.txt
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates libasound2 libudev1 tini \
 && grep '^playwright==' /tmp/requirements.txt > /tmp/playwright.txt \
 && pip install --no-cache-dir -r /tmp/playwright.txt \
 && playwright install --with-deps --only-shell chromium \
 && rm -rf /var/lib/apt/lists/* /tmp/*.txt

COPY assets /opt/oteryn/assets
COPY ui-assets /opt/oteryn/ui-assets
COPY oteryn-client browser_shim.py client_check.py /opt/oteryn/
RUN ln -s /opt/oteryn/client_check.py /usr/local/bin/client-check \
 && mkdir -m 1777 /out

ENV OTERYN_PLATFORM_URL=https://test.oteryn.com \
    OTERYN_GATEWAY_URL=https://test-gateway.oteryn.com \
    OTERYN_OAUTH_CLIENT_ID=019a0000-0000-7000-8000-0000000c11e7 \
    OTERYN_DEV_ROOT=/usr/share/ca-certificates/mozilla/ISRG_Root_X1.crt

USER 10001:10001
# tini reaps the browser helpers that outlive the client.
ENTRYPOINT ["tini", "--", "client-check"]
