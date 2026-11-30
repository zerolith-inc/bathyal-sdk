import { createHmac, timingSafeEqual } from "node:crypto";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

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

function verifySignature(
  secret: string,
  body: string,
  signature: string,
): boolean {
  if (!signature.startsWith("sha256=")) {
    return false;
  }
  const providedHex = signature.slice("sha256=".length);
  if (!/^[0-9a-f]{64}$/.test(providedHex)) {
    return false;
  }
  const expectedHex = createHmac("sha256", Buffer.from(secret, "utf8"))
    .update(Buffer.from(body, "utf8"))
    .digest("hex");
  return timingSafeEqual(
    Buffer.from(providedHex, "hex"),
    Buffer.from(expectedHex, "hex"),
  );
}

describe("fixtures/webhook.json", () => {
  it("declares expected header and algorithm", () => {
    expect(fixtures.header).toBe("X-Signature");
    expect(fixtures.algorithm).toBe("HMAC-SHA256");
    expect(fixtures.vectors.length).toBeGreaterThanOrEqual(8);
  });

  for (const vector of fixtures.vectors) {
    it(`${vector.name} (${vector.valid ? "valid" : "invalid"})`, () => {
      expect(() => JSON.parse(vector.body)).not.toThrow();
      expect(
        verifySignature(vector.secret, vector.body, vector.signature),
      ).toBe(vector.valid);
    });
  }
});
