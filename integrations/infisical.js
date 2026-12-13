const cloudOrigins = new Set([
  "https://eu.infisical.com",
  "https://app.infisical.com",
  "https://us.infisical.com",
]);

export async function checkInfisical(env, request = fetch) {
  const { OLYMPUS_INFISICAL_CLIENT_ID: clientId, OLYMPUS_INFISICAL_CLIENT_SECRET: clientSecret } = env;
  if (!clientId || !clientSecret) return { status: "unconfigured" };
  const origin = (env.OLYMPUS_INFISICAL_URL || "https://eu.infisical.com").replace(/\/$/, "");
  if (!cloudOrigins.has(origin)) return { status: "invalid-origin" };

  try {
    const response = await request(origin + "/api/v1/auth/universal-auth/login", {
      method: "POST",
      body: new URLSearchParams({ clientId, clientSecret }),
      redirect: "error",
      signal: AbortSignal.timeout(8000),
    });
    if (!response.ok) {
      await response.body?.cancel();
      return { status: [400, 401, 403].includes(response.status) ? "denied" : "unavailable" };
    }
    const result = await response.json();
    return { status: typeof result.accessToken === "string" && result.accessToken.length ? "authenticated" : "unavailable" };
  } catch {
    return { status: "unavailable" };
  }
}
