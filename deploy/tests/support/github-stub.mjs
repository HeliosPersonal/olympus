// Preload for the retention tests (`node --import`): answers the GitHub packages API from local
// files, so no test reaches the network. Every request is appended to STUB_LOG.
import { appendFileSync, readFileSync } from 'node:fs';

globalThis.fetch = async (url, init = {}) => {
  const method = init.method ?? 'GET';
  if (process.env.STUB_LOG) appendFileSync(process.env.STUB_LOG, `${method} ${url}\n`);
  if (method === 'DELETE') return new Response(null, { status: 204 });
  const page = new URL(url).searchParams.get('page');
  const body = page === '1' ? JSON.parse(readFileSync(process.env.STUB_VERSIONS, 'utf8')).versions : [];
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { 'content-type': 'application/json' },
  });
};
