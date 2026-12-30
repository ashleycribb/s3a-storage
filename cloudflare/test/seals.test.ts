// Match-seal ingestion API v1 (/v1/seals/match) — test-first.
// Covers: valid seal creation, GET verification, idempotent retry, hash chaining,
// 503 unconfigured secret, 401 unauthorized, 400 invalid payload, 404 unknown seal,
// immutability (no update/delete routes), and fall-through for unrelated routes.
import { test } from "node:test";
import assert from "node:assert/strict";
import { handleSealRoutes } from "../src/routes/seals.ts";
import { GatehavenVault } from "../src/do/GatehavenVault.ts";
import { canonicalJson, GENESIS_HASH, sha256Hex } from "../src/gatehaven/canonical.ts";
import type { Env } from "../src/types.ts";

const TEST_TOKEN = "test-gate-token-0123456789abcdef";

function makeFakeStorage() {
  const map = new Map<string, unknown>();
  return {
    map,
    get: async (key: string) => map.get(key),
    put: async (key: string, value: unknown) => {
      map.set(key, value);
    },
    delete: async (key: string) => {
      map.delete(key);
    },
    list: async () => map,
  };
}

type FakeStorage = ReturnType<typeof makeFakeStorage>;

function makeFakeEnv(token?: string) {
  const vaults = new Map<string, { vault: GatehavenVault; storage: FakeStorage }>();
  const env = {
    GATEHAVEN_VAULT: {
      idFromName: (name: string) => name,
      get: (id: string) => {
        let entry = vaults.get(id);
        if (!entry) {
          const storage = makeFakeStorage();
          const vault = new GatehavenVault(
            { storage } as unknown as DurableObjectState,
            {} as Env,
          );
          entry = { vault, storage };
          vaults.set(id, entry);
        }
        return { fetch: (req: Request) => entry!.vault.fetch(req) };
      },
    },
    S3A_GATE_TOKEN: token,
    __vaults: vaults,
  };
  return env as unknown as Env;
}

function validPayload(overrides: Record<string, unknown> = {}) {
  return {
    version: 1,
    matchId: "match-101",
    tournamentId: "tourney-42",
    screenshotContentHash: "a".repeat(64),
    extractedScore: { playerA: 2, playerB: 1 },
    agentDecision: "verified",
    verificationMethod: "dual_report_agreement",
    verifiedBy: "verifier-bot",
    reportedBy: "playerA",
    evidenceRefs: ["r2://screenshots/match-101.png"],
    decidedAt: "2026-12-30T02:00:00.000Z",
    ...overrides,
  };
}

function authHeaders(token: string = TEST_TOKEN): Record<string, string> {
  return { Authorization: `Bearer ${token}` };
}

test("POST /v1/seals/match creates immutable seal and GET retrieves it with payloadHash", async () => {
  const env = makeFakeEnv(TEST_TOKEN);
  const payload = validPayload();
  const expectedHash = await sha256Hex(canonicalJson(payload));

  const postRes = await handleSealRoutes(
    new Request("https://gate/v1/seals/match", {
      method: "POST",
      headers: { ...authHeaders(), "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    }),
    env,
  );
  assert.ok(postRes, "handler must match POST /v1/seals/match");
  assert.equal(postRes!.status, 201);
  const created = (await postRes!.json()) as any;
  assert.equal(created.ok, true);
  assert.equal(typeof created.sealId, "string");
  assert.ok(created.sealId.length > 0);
  assert.equal(created.payloadHash, expectedHash);
  assert.equal(typeof created.sealedAt, "string");
  assert.ok(!Number.isNaN(Date.parse(created.sealedAt)));

  const getRes = await handleSealRoutes(
    new Request(`https://gate/v1/seals/match/${encodeURIComponent(created.sealId)}`, {
      method: "GET",
      headers: authHeaders(),
    }),
    env,
  );
  assert.ok(getRes, "handler must match GET /v1/seals/match/:sealId");
  assert.equal(getRes!.status, 200);
  const fetched = (await getRes!.json()) as any;
  assert.equal(fetched.ok, true);
  assert.equal(fetched.sealId, created.sealId);
  assert.equal(fetched.payloadHash, expectedHash);
  assert.equal(fetched.sealedAt, created.sealedAt);
  assert.equal(fetched.seq, 1);
  assert.equal(fetched.prevHash, GENESIS_HASH);
  assert.deepEqual(fetched.payload, payload);
  assert.match(fetched.recordHash, /^[0-9a-f]{64}$/);
});

test("POST /v1/seals/match is idempotent on tournamentId + matchId + payloadHash", async () => {
  const env = makeFakeEnv(TEST_TOKEN);
  const payload = validPayload();
  const reordered = {
    decidedAt: payload.decidedAt,
    evidenceRefs: payload.evidenceRefs,
    reportedBy: payload.reportedBy,
    verifiedBy: payload.verifiedBy,
    verificationMethod: payload.verificationMethod,
    agentDecision: payload.agentDecision,
    extractedScore: { playerB: 1, playerA: 2 },
    screenshotContentHash: payload.screenshotContentHash,
    tournamentId: payload.tournamentId,
    matchId: payload.matchId,
    version: payload.version,
  };

  const firstRes = await handleSealRoutes(
    new Request("https://gate/v1/seals/match", {
      method: "POST",
      headers: { ...authHeaders(), "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    }),
    env,
  );
  assert.equal(firstRes!.status, 201);
  const first = (await firstRes!.json()) as any;

  const retryRes = await handleSealRoutes(
    new Request("https://gate/v1/seals/match", {
      method: "POST",
      headers: { ...authHeaders(), "Content-Type": "application/json" },
      body: JSON.stringify(reordered),
    }),
    env,
  );
  assert.equal(retryRes!.status, 201);
  const retry = (await retryRes!.json()) as any;

  assert.equal(retry.ok, true);
  assert.equal(retry.sealId, first.sealId);
  assert.equal(retry.payloadHash, first.payloadHash);
  assert.equal(retry.sealedAt, first.sealedAt);

  // Confirm no duplicate record was written in DO storage.
  const vaults = (env as any).__vaults as Map<string, { storage: FakeStorage }>;
  const ledger = vaults.get("match-seals:ledger");
  assert.ok(ledger, "ledger DO instance must exist");
  const meta = ledger!.storage.map.get("match_seal_meta") as any;
  assert.equal(meta.count, 1, "idempotent retry must not increment seal count");

  // A different payload for the same match chains a second record.
  const secondRes = await handleSealRoutes(
    new Request("https://gate/v1/seals/match", {
      method: "POST",
      headers: { ...authHeaders(), "Content-Type": "application/json" },
      body: JSON.stringify(validPayload({ verificationMethod: "admin_override" })),
    }),
    env,
  );
  assert.equal(secondRes!.status, 201);
  const second = (await secondRes!.json()) as any;
  assert.notEqual(second.sealId, first.sealId);
  assert.notEqual(second.payloadHash, first.payloadHash);

  const getFirst = await (
    await handleSealRoutes(
      new Request(`https://gate/v1/seals/match/${first.sealId}`, { headers: authHeaders() }),
      env,
    )
  )!.json() as any;
  const getSecond = await (
    await handleSealRoutes(
      new Request(`https://gate/v1/seals/match/${second.sealId}`, { headers: authHeaders() }),
      env,
    )
  )!.json() as any;
  assert.equal(getSecond.seq, 2);
  assert.equal(getSecond.prevHash, getFirst.recordHash);
});

test("auth: returns 503 when S3A_GATE_TOKEN is missing and 401 when bearer is missing/invalid", async () => {
  const unconfigured = makeFakeEnv(undefined);
  const post503 = await handleSealRoutes(
    new Request("https://gate/v1/seals/match", {
      method: "POST",
      headers: { ...authHeaders(), "Content-Type": "application/json" },
      body: JSON.stringify(validPayload()),
    }),
    unconfigured,
  );
  assert.equal(post503!.status, 503);

  const get503 = await handleSealRoutes(
    new Request("https://gate/v1/seals/match/seal-123", { headers: authHeaders() }),
    unconfigured,
  );
  assert.equal(get503!.status, 503);

  const env = makeFakeEnv(TEST_TOKEN);
  for (const headers of [
    {},
    { Authorization: "Basic dXNlcjpwYXNz" },
    { Authorization: "Bearer wrong-token" },
  ] as Record<string, string>[]) {
    const postRes = await handleSealRoutes(
      new Request("https://gate/v1/seals/match", {
        method: "POST",
        headers: { ...headers, "Content-Type": "application/json" },
        body: JSON.stringify(validPayload()),
      }),
      env,
    );
    assert.equal(postRes!.status, 401);

    const getRes = await handleSealRoutes(
      new Request("https://gate/v1/seals/match/seal-123", { headers }),
      env,
    );
    assert.equal(getRes!.status, 401);
  }
});

test("POST /v1/seals/match rejects invalid JSON and invalid MatchSealPayload fields with 400", async () => {
  const env = makeFakeEnv(TEST_TOKEN);

  const badJson = await handleSealRoutes(
    new Request("https://gate/v1/seals/match", {
      method: "POST",
      headers: { ...authHeaders(), "Content-Type": "application/json" },
      body: "{not json",
    }),
    env,
  );
  assert.equal(badJson!.status, 400);

  const invalidCases: Array<[string, unknown]> = [
    ["array body", []],
    ["wrong version", validPayload({ version: 2 })],
    ["missing matchId", validPayload({ matchId: "" })],
    ["missing tournamentId", validPayload({ tournamentId: "   " })],
    ["short hash", validPayload({ screenshotContentHash: "abc123" })],
    ["non-hex hash", validPayload({ screenshotContentHash: "g".repeat(64) })],
    ["non-object extractedScore", validPayload({ extractedScore: [2, 1] })],
    ["non-numeric extractedScore", validPayload({ extractedScore: { playerA: "2" } })],
    ["wrong agentDecision", validPayload({ agentDecision: "disputed" })],
    ["invalid verificationMethod", validPayload({ verificationMethod: "guess" })],
    ["missing verifiedBy", validPayload({ verifiedBy: "" })],
    ["missing reportedBy", validPayload({ reportedBy: "" })],
    ["non-array evidenceRefs", validPayload({ evidenceRefs: "r2://a.png" })],
    ["non-string evidenceRef", validPayload({ evidenceRefs: [123] })],
    ["invalid decidedAt", validPayload({ decidedAt: "not-a-date" })],
  ];

  for (const [label, body] of invalidCases) {
    const res = await handleSealRoutes(
      new Request("https://gate/v1/seals/match", {
        method: "POST",
        headers: { ...authHeaders(), "Content-Type": "application/json" },
        body: JSON.stringify(body),
      }),
      env,
    );
    assert.equal(res!.status, 400, `expected 400 for ${label}, got ${res!.status}`);
  }
});

test("GET unknown seal returns 404; mutations are not routed; unrelated routes fall through", async () => {
  const env = makeFakeEnv(TEST_TOKEN);

  const missing = await handleSealRoutes(
    new Request("https://gate/v1/seals/match/nonexistent-seal", { headers: authHeaders() }),
    env,
  );
  assert.equal(missing!.status, 404);

  for (const method of ["PUT", "PATCH", "DELETE"]) {
    const res = await handleSealRoutes(
      new Request("https://gate/v1/seals/match/some-id", { method, headers: authHeaders() }),
      env,
    );
    assert.equal(res, null, `${method} must not be routed`);
  }

  for (const path of ["/v1/gatehaven/accounts", "/health", "/api/status"]) {
    const res = await handleSealRoutes(new Request(`https://gate${path}`), env);
    assert.equal(res, null, `${path} must fall through`);
  }
});
