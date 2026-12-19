// Fake OIDC provider for the Rust API fixture (T10). Test-only: it signs tokens with a key
// generated at start and trusts whoever calls it. Never expose it beyond 127.0.0.1.
import { createServer } from "node:http";
import { generateKeyPairSync, randomBytes, sign } from "node:crypto";

const b64url = (input) => Buffer.from(input).toString("base64url");

export function startFakeOidc({ port = 4182, audience = "olympus-portal" } = {}) {
  const issuer = `http://127.0.0.1:${port}`;
  const { publicKey, privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const jwk = { ...publicKey.export({ format: "jwk" }), kid: "fixture-1", alg: "RS256", use: "sig" };
  const codes = new Map();
  let subject = "owner-sub";

  const idToken = (claims) => {
    const header = b64url(JSON.stringify({ alg: "RS256", typ: "JWT", kid: "fixture-1" }));
    const payload = b64url(JSON.stringify(claims));
    const signature = sign("RSA-SHA256", Buffer.from(`${header}.${payload}`), privateKey).toString("base64url");
    return `${header}.${payload}.${signature}`;
  };

  const server = createServer((req, res) => {
    const url = new URL(req.url, issuer);
    const json = (status, body) => {
      res.writeHead(status, { "content-type": "application/json", "cache-control": "no-store" });
      res.end(JSON.stringify(body));
    };
    if (req.method === "GET" && url.pathname === "/authorize") {
      const redirect = url.searchParams.get("redirect_uri");
      const state = url.searchParams.get("state");
      const nonce = url.searchParams.get("nonce");
      if (!redirect || !state || !nonce) return json(400, { error: "invalid_request" });
      const code = randomBytes(16).toString("hex");
      codes.set(code, { nonce, subject });
      const target = new URL(redirect);
      target.searchParams.set("code", code);
      target.searchParams.set("state", state);
      res.writeHead(302, { location: target.toString() });
      return res.end();
    }
    if (req.method === "POST" && url.pathname === "/token") {
      let raw = "";
      req.on("data", (chunk) => (raw += chunk));
      req.on("end", () => {
        const code = new URLSearchParams(raw).get("code");
        const entry = code && codes.get(code);
        if (!entry) return json(400, { error: "invalid_grant" });
        codes.delete(code);
        const now = Math.floor(Date.now() / 1000);
        json(200, {
          id_token: idToken({ iss: issuer, aud: audience, sub: entry.subject, nonce: entry.nonce, auth_time: now, iat: now, exp: now + 3600 }),
          token_type: "Bearer",
        });
      });
      return;
    }
    if (req.method === "GET" && url.pathname === "/jwks") return json(200, { keys: [jwk] });
    return json(404, { error: "not_found" });
  });

  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, "127.0.0.1", () =>
      resolve({
        issuer,
        setSubject: (value) => {
          subject = value;
        },
        close: () => new Promise((done) => server.close(() => done())),
      }),
    );
  });
}
