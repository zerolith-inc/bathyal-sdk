import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { Bathyal } from "../src/index.js";

const here = dirname(fileURLToPath(import.meta.url));
const specPath = resolve(here, "../../openapi/bathyal.json");

interface OpenApiSpec {
  paths: Record<string, Record<string, { operationId?: string }>>;
}

function snakeToCamel(name: string): string {
  return name.replace(/_([a-z])/g, (_, letter: string) => letter.toUpperCase());
}

describe("OpenAPI operation parity", () => {
  const spec = JSON.parse(readFileSync(specPath, "utf8")) as OpenApiSpec;
  const operationIds: string[] = [];

  for (const methods of Object.values(spec.paths)) {
    for (const [method, operation] of Object.entries(methods)) {
      if (
        ["get", "post", "put", "patch", "delete"].includes(
          method.toLowerCase(),
        ) &&
        operation.operationId
      ) {
        operationIds.push(operation.operationId);
      }
    }
  }

  it("extracts operations from openapi/bathyal.json", () => {
    expect(operationIds.length).toBeGreaterThanOrEqual(13);
    expect(operationIds).toContain("extract");
  });

  for (const operationId of operationIds) {
    const methodName = snakeToCamel(operationId);
    it(`exposes ${methodName} for operationId ${operationId}`, () => {
      const proto = Bathyal.prototype as unknown as Record<string, unknown>;
      expect(typeof proto[methodName]).toBe("function");
    });
  }

  it("exposes getVersionMarkdown and pagination iterators", () => {
    const proto = Bathyal.prototype as unknown as Record<string, unknown>;
    expect(typeof proto.getVersionMarkdown).toBe("function");
    expect(typeof proto.searchIter).toBe("function");
    expect(typeof proto.listHitsIter).toBe("function");
    expect(typeof proto.listMonitorHitsIter).toBe("function");
  });
});
