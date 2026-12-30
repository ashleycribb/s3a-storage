// cloudflare/src/routes/seals.ts
// Match-seal ingestion API v1 for Brakets' HttpSealClient.
// Public routes (forwarded to the GatehavenVault Durable Object under "match-seals:ledger"):
//   POST /v1/seals/match           — validate, hash, append idempotent immutable seal (201)
//   GET  /v1/seals/match/:sealId   — retrieve sealed record and payloadHash for verification (200)
// Auth: Authorization: Bearer <S3A_GATE_TOKEN> (503 if secret unconfigured; 401 if missing/invalid).
// Returns null for anything else so the worker falls through to the next router.

import type { Env } from "../types";
import { canonicalJson, sha256Hex } from "../gatehaven/canonical.ts";

export type MatchSealVerificationMethod =
  | "dual_report_agreement"
  | "evidence"
  | "admin_override";

export interface MatchSealPayload {
  version: 1;
  matchId: string;
  tournamentId: string;
  screenshotContentHash: string;
  extractedScore: Record<string, number>;
  agentDecision: "verified";
  verificationMethod: MatchSealVerificationMethod;
  verifiedBy: string;
  reportedBy: string;
  evidenceRefs: string[];
  decidedAt: string;
}

export const MATCH_SEAL_DO_NAME = "match-seals:ledger";

const SHA256_HEX_RE = /^[0-9a-fA-F]{64}$/;
const ISO_DATETIME_RE =
  /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})$/;
const VERIFICATION_METHODS = new Set<MatchSealVerificationMethod>([
  "dual_report_agreement",
  "evidence",
  "admin_override",
]);

function jsonResponse(data: unknown, status = 200): Response {
  return new Response(JSON.stringify(data), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function errorResponse(error: string, status: number): Response {
  return jsonResponse({ error }, status);
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isNonEmptyString(value: unknown): value is string {
  return typeof value === "string" && value.trim().length > 0;
}

function constantTimeEqual(a: string, b: string): boolean {
  const enc = new TextEncoder();
  const ab = enc.encode(a);
  const bb = enc.encode(b);
  if (ab.length !== bb.length) return false;
  let diff = 0;
  for (let i = 0; i < ab.length; i++) {
    diff |= ab[i] ^ bb[i];
  }
  return diff === 0;
}

function checkSealAuth(request: Request, env: Env): Response | null {
  const configured = env.S3A_GATE_TOKEN;
  if (typeof configured !== "string" || configured.trim().length === 0) {
    return errorResponse("S3A_GATE_TOKEN secret is not configured", 503);
  }
  const auth = request.headers.get("Authorization") ?? "";
  if (!auth.startsWith("Bearer ")) {
    return errorResponse("Missing bearer token", 401);
  }
  const provided = auth.slice(7).trim();
  if (!provided || !constantTimeEqual(provided, configured)) {
    return errorResponse("Invalid bearer token", 401);
  }
  return null;
}

export function validateMatchSealPayload(
  raw: unknown,
): { ok: true; payload: MatchSealPayload } | { ok: false; error: string } {
  if (!isPlainObject(raw)) {
    return { ok: false, error: "Body must be a JSON object" };
  }
  if (raw.version !== 1) {
    return { ok: false, error: "version must be 1" };
  }
  if (!isNonEmptyString(raw.matchId)) {
    return { ok: false, error: "matchId must be a non-empty string" };
  }
  if (!isNonEmptyString(raw.tournamentId)) {
    return { ok: false, error: "tournamentId must be a non-empty string" };
  }
  if (typeof raw.screenshotContentHash !== "string" || !SHA256_HEX_RE.test(raw.screenshotContentHash)) {
    return { ok: false, error: "screenshotContentHash must be a 64-character SHA-256 hex string" };
  }
  if (!isPlainObject(raw.extractedScore)) {
    return { ok: false, error: "extractedScore must be a JSON object mapping string to number" };
  }
  const extractedScore: Record<string, number> = {};
  for (const [k, v] of Object.entries(raw.extractedScore)) {
    if (typeof v !== "number" || !Number.isFinite(v)) {
      return { ok: false, error: `extractedScore.${k} must be a finite number` };
    }
    extractedScore[k] = v;
  }
  if (raw.agentDecision !== "verified") {
    return { ok: false, error: 'agentDecision must be "verified"' };
  }
  if (
    typeof raw.verificationMethod !== "string" ||
    !VERIFICATION_METHODS.has(raw.verificationMethod as MatchSealVerificationMethod)
  ) {
    return {
      ok: false,
      error: "verificationMethod must be one of dual_report_agreement, evidence, admin_override",
    };
  }
  if (!isNonEmptyString(raw.verifiedBy)) {
    return { ok: false, error: "verifiedBy must be a non-empty string" };
  }
  if (!isNonEmptyString(raw.reportedBy)) {
    return { ok: false, error: "reportedBy must be a non-empty string" };
  }
  if (!Array.isArray(raw.evidenceRefs) || !raw.evidenceRefs.every((r) => typeof r === "string")) {
    return { ok: false, error: "evidenceRefs must be an array of strings" };
  }
  if (
    typeof raw.decidedAt !== "string" ||
    !ISO_DATETIME_RE.test(raw.decidedAt) ||
    Number.isNaN(Date.parse(raw.decidedAt))
  ) {
    return { ok: false, error: "decidedAt must be a valid ISO 8601 datetime string" };
  }

  return {
    ok: true,
    payload: {
      version: 1,
      matchId: raw.matchId,
      tournamentId: raw.tournamentId,
      screenshotContentHash: raw.screenshotContentHash,
      extractedScore,
      agentDecision: "verified",
      verificationMethod: raw.verificationMethod as MatchSealVerificationMethod,
      verifiedBy: raw.verifiedBy,
      reportedBy: raw.reportedBy,
      evidenceRefs: [...raw.evidenceRefs],
      decidedAt: raw.decidedAt,
    },
  };
}

function getSealLedgerStub(env: Env) {
  return env.GATEHAVEN_VAULT.get(env.GATEHAVEN_VAULT.idFromName(MATCH_SEAL_DO_NAME));
}

export async function handleSealRoutes(request: Request, env: Env): Promise<Response | null> {
  const url = new URL(request.url);
  const parts = url.pathname.split("/").filter(Boolean);
  if (parts[0] !== "v1" || parts[1] !== "seals" || parts[2] !== "match") {
    return null;
  }

  // POST /v1/seals/match
  if (parts.length === 3 && request.method === "POST") {
    const authErr = checkSealAuth(request, env);
    if (authErr) return authErr;

    let rawBody: unknown;
    try {
      rawBody = await request.json();
    } catch {
      return errorResponse("Invalid JSON body", 400);
    }

    const validated = validateMatchSealPayload(rawBody);
    if (!validated.ok) {
      return errorResponse(validated.error, 400);
    }

    const payloadHash = await sha256Hex(canonicalJson(validated.payload));
    const stub = getSealLedgerStub(env);
    const internalUrl = new URL(request.url);
    internalUrl.pathname = "/seals/match";
    return stub.fetch(
      new Request(internalUrl.toString(), {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          payload: validated.payload,
          payloadHash,
        }),
      }),
    );
  }

  // GET /v1/seals/match/:sealId
  if (parts.length === 4 && request.method === "GET") {
    const authErr = checkSealAuth(request, env);
    if (authErr) return authErr;

    let sealId: string;
    try {
      sealId = decodeURIComponent(parts[3]);
    } catch {
      return errorResponse("Invalid sealId encoding", 400);
    }
    if (!sealId.trim()) {
      return errorResponse("sealId must be non-empty", 400);
    }

    const stub = getSealLedgerStub(env);
    const internalUrl = new URL(request.url);
    internalUrl.pathname = `/seals/match/${encodeURIComponent(sealId)}`;
    return stub.fetch(new Request(internalUrl.toString(), { method: "GET" }));
  }

  return null;
}
