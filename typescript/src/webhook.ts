import { BathyalError, WebhookSignatureError } from "./errors.js";
import type { WebhookHit } from "./types.js";

const SIGNATURE_PREFIX = "sha256=";
const LOWERCASE_HEX_64 = /^[0-9a-f]{64}$/;
const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder();

function toBytes(input: string | Uint8Array): Uint8Array<ArrayBuffer> {
  if (typeof input === "string") {
    return textEncoder.encode(input);
  }
  const copy = new Uint8Array(input.byteLength);
  copy.set(input);
  return copy;
}

function hexToBytes(hex: string): Uint8Array {
  const bytes = new Uint8Array(32);
  for (let i = 0; i < 32; i++) {
    bytes[i] = Number.parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  }
  return bytes;
}

function constantTimeEqual(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) {
    return false;
  }
  let diff = 0;
  for (let i = 0; i < a.length; i++) {
    diff |= (a[i] ?? 0) ^ (b[i] ?? 0);
  }
  return diff === 0;
}

export async function verifyWebhookSignature(
  rawBody: string | Uint8Array,
  signatureHeader: string | null | undefined,
  secret: string,
): Promise<boolean> {
  if (
    !signatureHeader ||
    !secret ||
    !signatureHeader.startsWith(SIGNATURE_PREFIX)
  ) {
    return false;
  }
  const providedHex = signatureHeader.slice(SIGNATURE_PREFIX.length);
  if (!LOWERCASE_HEX_64.test(providedHex)) {
    return false;
  }

  const key = await globalThis.crypto.subtle.importKey(
    "raw",
    toBytes(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
  const digest = await globalThis.crypto.subtle.sign(
    "HMAC",
    key,
    toBytes(rawBody),
  );
  const expectedBytes = new Uint8Array(digest);
  const providedBytes = hexToBytes(providedHex);
  return constantTimeEqual(providedBytes, expectedBytes);
}

function isWebhookHit(value: unknown): value is WebhookHit {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const obj = value as Record<string, unknown>;
  return (
    typeof obj.hit_id === "string" &&
    typeof obj.monitor_id === "string" &&
    typeof obj.matched === "string" &&
    (obj.network === "onion" || obj.network === "telegram") &&
    typeof obj.source === "string" &&
    typeof obj.url === "string" &&
    typeof obj.version_id === "number" &&
    typeof obj.snippet === "string" &&
    typeof obj.first_seen === "string"
  );
}

export async function parseWebhookHit(
  rawBody: string | Uint8Array,
  signatureHeader: string | null | undefined,
  secret: string,
): Promise<WebhookHit> {
  const valid = await verifyWebhookSignature(rawBody, signatureHeader, secret);
  if (!valid) {
    throw new WebhookSignatureError("Invalid webhook signature");
  }

  const bodyText =
    typeof rawBody === "string" ? rawBody : textDecoder.decode(rawBody);
  let parsed: unknown;
  try {
    parsed = JSON.parse(bodyText);
  } catch (cause) {
    throw new BathyalError("Webhook body is not valid JSON", { cause });
  }

  if (!isWebhookHit(parsed)) {
    throw new BathyalError("Webhook payload does not match WebhookHit schema");
  }
  return parsed;
}
