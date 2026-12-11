// Loopback HTTPS for the browser and Platform's authenticated TLS mail sink.
import fs from 'node:fs';
import http from 'node:http';
import https from 'node:https';
import path from 'node:path';
import { createRequire } from 'node:module';
import { pathToFileURL } from 'node:url';

const work = process.env.FULL_STACK_WORK;
const e2e = path.join(process.env.PLATFORM_SOURCE, 'portal-rs/e2e');
const require = createRequire(path.join(e2e, 'package.json'));
const { SMTPServer } = require('smtp-server');
const { mailSinkOptions } = await import(pathToFileURL(path.join(e2e, 'support/mail-sink.mjs')).href);
const env = JSON.parse(fs.readFileSync(path.join(work, 'portal-extra.json'), 'utf8'));
const tls = {
  cert: fs.readFileSync(path.join(work, 'localhost.pem')),
  key: fs.readFileSync(path.join(work, 'localhost.key')),
};

const sink = new SMTPServer(mailSinkOptions({
  tls, secure: true, username: env.OTERYN_SMTP_USERNAME, password: env.OTERYN_SMTP_PASSWORD,
  messages: {
    push(message) {
      fs.appendFileSync(path.join(work, 'mail.jsonl'), JSON.stringify(message) + '\n', { mode: 0o600 });
    },
  },
}));
const proxy = https.createServer(tls, (request, response) => {
  const upstream = http.request({
    hostname: '127.0.0.1', port: process.env.GAME_PLATFORM_HTTP_PORT || 18080,
    path: request.url, method: request.method, headers: request.headers,
  }, result => {
    response.writeHead(result.statusCode, result.headers);
    result.pipe(response);
  });
  upstream.on('error', () => {
    if (!response.headersSent) response.writeHead(502);
    response.end();
  });
  request.on('aborted', () => upstream.destroy());
  request.pipe(upstream);
});

function listen(server, port) {
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, '127.0.0.1', () => {
      server.removeListener('error', reject);
      server.on('error', () => console.error('full-stack loopback listener error'));
      resolve();
    });
  });
}

try {
  await listen(sink, Number(env.OTERYN_SMTP_PORT));
  await listen(proxy, Number(new URL(env.OTERYN_PUBLIC_ORIGIN).port));
  fs.writeFileSync(path.join(work, 'network-ready'), '');
} catch {
  console.error('full-stack HTTPS or SMTP listener could not start');
  process.exit(1);
}
