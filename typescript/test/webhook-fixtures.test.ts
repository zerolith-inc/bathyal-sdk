import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import {
  BathyalError,
  WebhookSignatureError,
  parseWebhookHit,
  verifyWebhookSignature,
} from "../src/index.js";

interface WebhookVector {
  name: string;
  kind: "hit" | "test";
  valid: boolean;
  secret: string;
  body: string;
  signature: string;
}

interface WebhookFixtureFile {
  header: string;
  algorithm: string;
  vectors: WebhookVector[];
}

const here = dirname(fileURLToPath(import.meta.url));
const fixturePath = resolve(here, "../../fixtures/webhook.json");
const fixtures = JSON.parse(
  readFileSync(fixturePath, "utf8"),
) as WebhookFixtureFile;

describe("fixtures/webhook.json", () => {
  it("declares expected header and algorithm", () => {
    expect(fixtures.header).toBe("X-Signature");
    expect(fixtures.algorithm).toBe("HMAC-SHA256");
    expect(fixtures.vectors.length).toBeGreaterThanOrEqual(8);
  });

  for (const vector of fixtures.vectors) {
    it(`verifyWebhookSignature: ${vector.name} (${vector.valid ? "valid" : "invalid"})`, async () => {
      expect(() => JSON.parse(vector.body)).not.toThrow();
      expect(
        await verifyWebhookSignature(
          vector.body,
          vector.signature,
          vector.secret,
        ),
      ).toBe(vector.valid);
      expect(
        await verifyWebhookSignature(
          new TextEncoder().encode(vector.body),
          vector.signature,
          vector.secret,
        ),
      ).toBe(vector.valid);
    });

    if (vector.kind === "hit") {
      it(`parseWebhookHit: ${vector.name}`, async () => {
        if (vector.valid) {
          const hit = await parseWebhookHit(
            vector.body,
            vector.signature,
            vector.secret,
          );
          const parsed = JSON.parse(vector.body) as {
            hit_id: string;
            monitor_id: string;
            version_id: number;
          };
          expect(hit.hit_id).toBe(parsed.hit_id);
          expect(hit.monitor_id).toBe(parsed.monitor_id);
          expect(hit.version_id).toBe(parsed.version_id);
        } else {
          await expect(
            parseWebhookHit(vector.body, vector.signature, vector.secret),
          ).rejects.toBeInstanceOf(WebhookSignatureError);
        }
      });
    } else if (vector.kind === "test" && vector.valid) {
      it(`parseWebhookHit rejects test payload: ${vector.name}`, async () => {
        await expect(
          parseWebhookHit(vector.body, vector.signature, vector.secret),
        ).rejects.toBeInstanceOf(BathyalError);
      });
    }
  }

  it("rejects uppercase hex and null/undefined signatures", async () => {
    const valid = fixtures.vectors[0];
    expect(valid).toBeDefined();
    if (!valid) return;
    expect(
      await verifyWebhookSignature(
        valid.body,
        valid.signature.toUpperCase(),
        valid.secret,
      ),
    ).toBe(false);
    expect(await verifyWebhookSignature(valid.body, null, valid.secret)).toBe(
      false,
    );
    expect(
      await verifyWebhookSignature(valid.body, undefined, valid.secret),
    ).toBe(false);
    expect(await verifyWebhookSignature(valid.body, valid.signature, "")).toBe(
      false,
    );
  });
});
