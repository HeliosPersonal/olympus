import test from "node:test";
import assert from "node:assert/strict";
import { checkInfisical } from "../src/integrations/infisical.js";

const env = { OLYMPUS_INFISICAL_CLIENT_ID: "test-id", OLYMPUS_INFISICAL_CLIENT_SECRET: "test-secret" };

test("Infisical probe authenticates without returning the access token", async () => {
  const result = await checkInfisical(env, async (url, options) => {
    assert.equal(url, "https://eu.infisical.com/api/v1/auth/universal-auth/login");
    assert.equal(options.body.get("clientSecret"), "test-secret");
    assert.equal(options.redirect, "error");
    return Response.json({ accessToken: "test-token" });
  });
  assert.deepEqual(result, { status: "authenticated" });
});

test("Infisical probe skips unconfigured identities and untrusted destinations", async () => {
  const responses = [];
  const request = async () => { responses.push(true); };
  assert.deepEqual(await checkInfisical({}, request), { status: "unconfigured" });
  assert.deepEqual(await checkInfisical({ ...env, OLYMPUS_INFISICAL_URL: "https://other.invalid" }, request), { status: "invalid-origin" });
  assert.deepEqual(responses, []);
  assert.deepEqual(await checkInfisical(env, async () => new Response("sensitive provider error", {status: 401})), {status: "denied"});
});
