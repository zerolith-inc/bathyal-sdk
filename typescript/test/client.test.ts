import {
  type IncomingMessage,
  type ServerResponse,
  createServer,
} from "node:http";
import type { AddressInfo } from "node:net";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import {
  AuthenticationError,
  Bathyal,
  BathyalError,
  ConflictError,
  ConnectionError,
  type ExcerptsConfig,
  type ExtractRequest,
  type ExtractResponse,
  ForbiddenError,
  InsufficientBalanceError,
  InvalidRequestError,
  NotFoundError,
  RateLimitError,
  SDK_VERSION,
  type SearchMode,
  type SearchPlan,
  type SearchRequest,
  type SearchResponse,
  ServerError,
  TimeoutError,
} from "../src/index.js";

const SAMPLE_SEARCH_PLAN = {
  mode: "keyword",
  queries: ["example.com"],
  identifiers: [{ kind: "domain", value: "example.com" }],
  reranked: false,
};

const SAMPLE_SEARCH_RESULT = {
  site_id: 42,
  network: "onion",
  source: "example.onion",
  mirrors: 1,
  alive: true,
  url: "http://example.onion/post/1",
  version_id: 101,
  title: "Leak",
  snippet: "snippet",
  excerpts: [],
  first_seen: "2026-04-01T00:00:00Z",
  last_seen: "2026-04-02T00:00:00Z",
  published_at: null,
  deleted_at: null,
  lang: "en",
  kind: "leak_site",
  score: 1.25,
};

const SAMPLE_EXTRACT_RESPONSE = {
  version_id: 101,
  url: "http://example.onion/post/1",
  network: "onion",
  source: "example.onion",
  site_id: 42,
  kind: "leak_site",
  title: "Leak",
  lang: "en",
  event_at: "2026-04-01T00:00:00Z",
  deleted_at: null,
  victims: [
    {
      name: "Acme Corp",
      domain: "acme.example",
      country: "US",
      industry: "Healthcare",
      data_size: "420 GB",
      published: "2026-04-01",
      deadline: null,
      description: "Internal files exposed.",
      method: "model",
    },
  ],
  listings: [],
  posts: [
    {
      author: "operator",
      title: "Acme update",
      date: "2026-04-01",
      posted_at: null,
      text: "Sample leak post.",
      method: "rules",
    },
  ],
  identifiers: [{ kind: "domain", value: "acme.example" }],
  indicators: [{ kind: "cve", value: "CVE-2026-0001" }],
  credential_exposure: { detected: false, count: 0 },
  extraction: {
    types: ["victims", "posts"],
    complete: true,
    truncated: false,
  },
};

const SAMPLE_MONITOR = {
  id: "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
  name: "example",
  kind: "domain",
  pattern: "example.com",
  filters: { lang: ["en"] },
  webhook_url: "https://hooks.example.com/bathyal",
  status: "active",
  backfill_days: 7,
  created_at: "2026-04-01T00:00:00Z",
  next_bill_at: "2026-05-01T00:00:00Z",
  last_hit_at: null,
  hits_7d: 0,
  hits_total: 0,
  delivery: {
    undelivered: 0,
    last_http_status: 200,
    last_tried_at: "2026-04-01T01:00:00Z",
  },
};

const SAMPLE_HIT = {
  id: "11111111-2222-4333-8444-555555555555",
  monitor_id: SAMPLE_MONITOR.id,
  monitor_name: "example",
  version_id: 101,
  url: "http://example.onion/post/1",
  network: "onion",
  source: "example.onion",
  site_id: 42,
  title: "Leak",
  snippet: "matched example.com",
  kind: "leak_site",
  lang: "en",
  first_seen: "2026-04-01T00:00:00Z",
  published_at: null,
  deleted_at: null,
  alive: true,
  backfill: false,
  created_at: "2026-04-01T00:00:00Z",
  delivery_status: "delivered",
  attempts: 1,
  last_http_status: 200,
  last_error: null,
  last_tried_at: "2026-04-01T00:01:00Z",
  delivered_at: "2026-04-01T00:01:00Z",
  next_try_at: null,
};

const SAMPLE_VERSION_DETAIL = {
  version_id: 101,
  url: "http://example.onion/post/1",
  network: "onion",
  source: "example.onion",
  site_id: 42,
  kind: "leak_site",
  lang: "en",
  mirrors: 1,
  alive: true,
  dead_since: null,
  deleted_at: null,
  title: "Leak",
  first_seen: "2026-04-01T00:00:00Z",
  last_seen: "2026-04-02T00:00:00Z",
  published_at: null,
  event_at: "2026-04-01T00:00:00Z",
  previous_version_id: null,
  identifiers: [{ kind: "domain", value: "example.com" }],
  versions: [
    { version_id: 101, title: "Leak", event_at: "2026-04-01T00:00:00Z" },
  ],
  version_count: 1,
  markdown: "# Leak\n\nBody text.",
};

const SAMPLE_FETCH_RESULT = {
  url: "http://example.onion/post/1",
  final_url: "http://example.onion/post/1",
  status: 200,
  fetched_at: "2026-04-01T00:00:00Z",
  content_type: "text/html",
  title: "Leak",
  markdown: "# Leak",
};

interface RecordedRequest {
  method: string;
  url: string;
  headers: Record<string, string | string[] | undefined>;
  body: string;
}

describe("Bathyal client over local HTTP server", () => {
  let baseUrl = "";
  let server: ReturnType<typeof createServer>;
  let recorded: RecordedRequest[] = [];
  let nextHandler:
    | ((req: IncomingMessage, res: ServerResponse, body: string) => void)
    | null = null;

  beforeAll(async () => {
    server = createServer((req, res) => {
      const chunks: Buffer[] = [];
      req.on("data", (chunk: Buffer) => chunks.push(chunk));
      req.on("end", () => {
        const body = Buffer.concat(chunks).toString("utf8");
        recorded.push({
          method: req.method ?? "",
          url: req.url ?? "",
          headers: req.headers,
          body,
        });
        if (nextHandler) {
          const handler = nextHandler;
          nextHandler = null;
          handler(req, res, body);
          return;
        }
        const url = new URL(req.url ?? "/", "http://127.0.0.1");
        if (req.method === "POST" && url.pathname === "/v1/search") {
          res.writeHead(200, { "content-type": "application/json" });
          res.end(
            JSON.stringify({
              results: [SAMPLE_SEARCH_RESULT],
              cursor: null,
              plan: SAMPLE_SEARCH_PLAN,
            }),
          );
        } else if (req.method === "POST" && url.pathname === "/v1/fetch") {
          res.writeHead(200, { "content-type": "application/json" });
          res.end(JSON.stringify(SAMPLE_FETCH_RESULT));
        } else if (req.method === "POST" && url.pathname === "/v1/extract") {
          res.writeHead(200, { "content-type": "application/json" });
          res.end(JSON.stringify(SAMPLE_EXTRACT_RESPONSE));
        } else if (
          req.method === "GET" &&
          url.pathname === "/v1/versions/101"
        ) {
          if (req.headers.accept === "application/json") {
            res.writeHead(200, { "content-type": "application/json" });
            res.end(JSON.stringify(SAMPLE_VERSION_DETAIL));
          } else {
            res.writeHead(200, {
              "content-type": "text/markdown; charset=utf-8",
            });
            res.end("# Leak\n\nBody text.");
          }
        } else if (req.method === "POST" && url.pathname === "/v1/monitors") {
          res.writeHead(201, { "content-type": "application/json" });
          res.end(JSON.stringify({ ...SAMPLE_MONITOR, secret: "sec_123" }));
        } else if (req.method === "GET" && url.pathname === "/v1/monitors") {
          res.writeHead(200, { "content-type": "application/json" });
          res.end(JSON.stringify({ monitors: [SAMPLE_MONITOR] }));
        } else if (
          req.method === "PATCH" &&
          url.pathname === `/v1/monitors/${SAMPLE_MONITOR.id}`
        ) {
          res.writeHead(200, { "content-type": "application/json" });
          res.end(JSON.stringify({ ...SAMPLE_MONITOR, status: "paused" }));
        } else if (
          req.method === "DELETE" &&
          url.pathname === `/v1/monitors/${SAMPLE_MONITOR.id}`
        ) {
          res.writeHead(204);
          res.end();
        } else if (
          req.method === "POST" &&
          url.pathname === `/v1/monitors/${SAMPLE_MONITOR.id}/rotate-secret`
        ) {
          res.writeHead(200, { "content-type": "application/json" });
          res.end(JSON.stringify({ secret: "sec_rotated" }));
        } else if (
          req.method === "POST" &&
          url.pathname === `/v1/monitors/${SAMPLE_MONITOR.id}/test`
        ) {
          res.writeHead(200, { "content-type": "application/json" });
          res.end(
            JSON.stringify({
              ok: true,
              http_status: 200,
              error: null,
              duration_ms: 15,
            }),
          );
        } else if (
          req.method === "GET" &&
          url.pathname === `/v1/monitors/${SAMPLE_MONITOR.id}/hits`
        ) {
          res.writeHead(200, { "content-type": "application/json" });
          res.end(JSON.stringify({ hits: [SAMPLE_HIT], cursor: null }));
        } else if (req.method === "GET" && url.pathname === "/v1/hits") {
          res.writeHead(200, { "content-type": "application/json" });
          res.end(JSON.stringify({ hits: [SAMPLE_HIT], cursor: null }));
        } else if (
          req.method === "POST" &&
          url.pathname ===
            `/v1/monitors/${SAMPLE_MONITOR.id}/hits/${SAMPLE_HIT.id}/redeliver`
        ) {
          res.writeHead(200, { "content-type": "application/json" });
          res.end(JSON.stringify(SAMPLE_HIT));
        } else {
          res.writeHead(404, { "content-type": "application/json" });
          res.end(JSON.stringify({ error: "not found" }));
        }
      });
    });

    await new Promise<void>((resolveListen) => {
      server.listen(0, "127.0.0.1", () => resolveListen());
    });
    const addr = server.address() as AddressInfo;
    baseUrl = `http://127.0.0.1:${addr.port}`;
  });

  afterAll(async () => {
    await new Promise<void>((resolveClose, rejectClose) => {
      server.close((err) => (err ? rejectClose(err) : resolveClose()));
    });
  });

  it("constructs from BATHYAL_API_KEY and rejects missing key", () => {
    const prev = process.env.BATHYAL_API_KEY;
    Reflect.deleteProperty(process.env, "BATHYAL_API_KEY");
    try {
      expect(() => new Bathyal()).toThrow(AuthenticationError);
      process.env.BATHYAL_API_KEY = "bth_env_key";
      const client = new Bathyal({ baseUrl });
      expect(client).toBeInstanceOf(Bathyal);
    } finally {
      if (prev === undefined) {
        Reflect.deleteProperty(process.env, "BATHYAL_API_KEY");
      } else {
        process.env.BATHYAL_API_KEY = prev;
      }
    }
  });

  it("exercises all 14 client methods with expected headers and content negotiation", async () => {
    recorded = [];
    const client = new Bathyal({ apiKey: "bth_test_key", baseUrl });

    const searchRes = await client.search({ query: "example.com", limit: 10 });
    expect(searchRes.results).toHaveLength(1);
    expect(searchRes.plan.mode).toBe("keyword");
    expect(recorded[0]?.headers.authorization).toBe("Bearer bth_test_key");
    expect(recorded[0]?.headers["user-agent"]).toBe(
      `bathyal-ts/${SDK_VERSION}`,
    );

    const fetchRes = await client.fetch({ url: "http://example.onion/post/1" });
    expect(fetchRes.status).toBe(200);

    const extractReq = {
      version_id: 101,
      types: ["victims", "posts"],
    } satisfies ExtractRequest;
    const extractRes: ExtractResponse = await client.extract(extractReq);
    expect(extractRes.victims).toHaveLength(1);
    expect(extractRes.extraction.complete).toBe(true);
    expect(JSON.parse(recorded[2]?.body ?? "{}")).toEqual({
      version_id: 101,
      types: ["victims", "posts"],
    });

    const versionDetail = await client.getVersion(101);
    expect(versionDetail.version_id).toBe(101);
    expect(versionDetail.markdown).toBe("# Leak\n\nBody text.");
    expect(recorded[3]?.headers.accept).toBe("application/json");

    const versionMd = await client.getVersionMarkdown(101);
    expect(versionMd).toBe("# Leak\n\nBody text.");
    expect(recorded[4]?.headers.accept).toBe("text/markdown");

    const created = await client.createMonitor({
      kind: "domain",
      pattern: "example.com",
      webhook_url: "https://hooks.example.com/bathyal",
    });
    expect(created.secret).toBe("sec_123");

    const monitors = await client.listMonitors();
    expect(monitors.monitors).toHaveLength(1);

    const updated = await client.updateMonitor(SAMPLE_MONITOR.id, {
      status: "paused",
    });
    expect(updated.status).toBe("paused");

    const deleted = await client.deleteMonitor(SAMPLE_MONITOR.id);
    expect(deleted).toBeUndefined();

    const rotated = await client.rotateMonitorSecret(SAMPLE_MONITOR.id);
    expect(rotated.secret).toBe("sec_rotated");

    const tested = await client.testMonitorWebhook(SAMPLE_MONITOR.id);
    expect(tested.ok).toBe(true);

    const monitorHits = await client.listMonitorHits(SAMPLE_MONITOR.id, {
      limit: 5,
      delivery_status: "delivered",
    });
    expect(monitorHits.hits).toHaveLength(1);
    expect(recorded[11]?.url).toContain("limit=5");
    expect(recorded[11]?.url).toContain("delivery_status=delivered");

    const orgHits = await client.listHits({
      limit: 10,
      delivery_status: "failed",
    });
    expect(orgHits.hits).toHaveLength(1);
    expect(recorded[12]?.url).toContain("delivery_status=failed");

    const redelivered = await client.redeliverHit(
      SAMPLE_MONITOR.id,
      SAMPLE_HIT.id,
    );
    expect(redelivered.id).toBe(SAMPLE_HIT.id);
  });

  it("supports semantic search with objective, mode, and excerpts", async () => {
    recorded = [];
    nextHandler = (_req, res) => {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(
        JSON.stringify({
          results: [
            {
              ...SAMPLE_SEARCH_RESULT,
              excerpts: ["Acme Corp healthcare breach posted."],
            },
          ],
          cursor: null,
          plan: {
            mode: "hybrid",
            queries: ["healthcare ransomware victims"],
            identifiers: [],
            reranked: true,
          },
        }),
      );
    };

    const client = new Bathyal({ apiKey: "bth_test_key", baseUrl });
    const mode = "hybrid" satisfies SearchMode;
    const excerpts = { max_chars_per_result: 1500 } satisfies ExcerptsConfig;
    const request = {
      objective: "Find recent ransomware victims in healthcare",
      mode,
      excerpts,
    } satisfies SearchRequest;
    const res: SearchResponse = await client.search(request);
    const plan: SearchPlan = res.plan;

    expect(plan.mode).toBe("hybrid");
    expect(plan.reranked).toBe(true);
    expect(res.results[0]?.excerpts).toEqual([
      "Acme Corp healthcare breach posted.",
    ]);
    expect(JSON.parse(recorded[0]?.body ?? "{}")).toEqual({
      objective: "Find recent ransomware victims in healthcare",
      mode: "hybrid",
      excerpts: { max_chars_per_result: 1500 },
    });
  });

  it("maps HTTP errors, X-Request-Id, and non-JSON error bodies", async () => {
    const cases: Array<[number, new (...args: never[]) => BathyalError]> = [
      [400, InvalidRequestError],
      [413, InvalidRequestError],
      [415, InvalidRequestError],
      [422, InvalidRequestError],
      [401, AuthenticationError],
      [402, InsufficientBalanceError],
      [403, ForbiddenError],
      [404, NotFoundError],
      [409, ConflictError],
      [429, RateLimitError],
      [500, ServerError],
      [502, ServerError],
      [504, ServerError],
    ];

    for (const [status, ErrorClass] of cases) {
      const mockFetch: typeof globalThis.fetch = async () =>
        new Response(JSON.stringify({ error: `err-${status}` }), {
          status,
          headers: {
            "content-type": "application/json",
            "x-request-id": `req-${status}`,
            ...(status === 429 ? { "retry-after": "3" } : {}),
          },
        });
      const client = new Bathyal({
        apiKey: "bth_key",
        baseUrl: "https://api.bathyal.ai",
        maxRetries: 0,
        fetch: mockFetch,
      });
      try {
        await client.listMonitors();
        expect.unreachable(`expected status ${status} to throw`);
      } catch (err) {
        expect(err).toBeInstanceOf(ErrorClass);
        expect(err).toBeInstanceOf(BathyalError);
        const bErr = err as BathyalError;
        expect(bErr.status).toBe(status);
        expect(bErr.message).toBe(`err-${status}`);
        expect(bErr.requestId).toBe(`req-${status}`);
        if (err instanceof RateLimitError) {
          expect(err.retryAfter).toBe(3);
        }
      }
    }

    // Non-JSON error body fallback
    nextHandler = (_req, res) => {
      res.writeHead(502, {
        "content-type": "text/plain",
        "x-request-id": "req-plain-502",
      });
      res.end("upstream onion unreachable");
    };
    const client = new Bathyal({ apiKey: "bth_key", baseUrl, maxRetries: 2 });
    await expect(
      client.fetch({ url: "http://example.onion/" }),
    ).rejects.toMatchObject({
      status: 502,
      message: "upstream onion unreachable",
      requestId: "req-plain-502",
    });
  });

  it("raises TimeoutError when server exceeds client timeout", async () => {
    nextHandler = (_req, res) => {
      setTimeout(() => {
        res.writeHead(200, { "content-type": "application/json" });
        res.end(JSON.stringify({ monitors: [] }));
      }, 200);
    };
    const client = new Bathyal({
      apiKey: "bth_key",
      baseUrl,
      timeout: 30,
      maxRetries: 0,
    });
    await expect(client.listMonitors()).rejects.toBeInstanceOf(TimeoutError);
  });
});

describe("Retry invariants", () => {
  it("retries 429 for EVERY operation including createMonitor and honors Retry-After", async () => {
    let attempts = 0;
    const mockFetch: typeof globalThis.fetch = async () => {
      attempts += 1;
      if (attempts <= 2) {
        return new Response(JSON.stringify({ error: "slow down" }), {
          status: 429,
          headers: { "content-type": "application/json", "retry-after": "0" },
        });
      }
      return new Response(
        JSON.stringify({ ...SAMPLE_MONITOR, secret: "sec_ok" }),
        {
          status: 201,
          headers: { "content-type": "application/json" },
        },
      );
    };

    const client = new Bathyal({
      apiKey: "bth_key",
      maxRetries: 2,
      fetch: mockFetch,
    });
    const res = await client.createMonitor({
      kind: "domain",
      pattern: "example.com",
    });
    expect(res.secret).toBe("sec_ok");
    expect(attempts).toBe(3);
  });

  it("retries 500 and 503 for search, fetch, extract, GET, and DELETE", async () => {
    for (const status of [500, 503]) {
      for (const op of [
        "search",
        "fetch",
        "extract",
        "getVersion",
        "deleteMonitor",
      ] as const) {
        let attempts = 0;
        const mockFetch: typeof globalThis.fetch = async () => {
          attempts += 1;
          if (attempts === 1) {
            return new Response(JSON.stringify({ error: "transient" }), {
              status,
              headers: { "content-type": "application/json" },
            });
          }
          if (op === "deleteMonitor") {
            return new Response(null, { status: 204 });
          }
          if (op === "search") {
            return new Response(
              JSON.stringify({
                results: [],
                cursor: null,
                plan: SAMPLE_SEARCH_PLAN,
              }),
              {
                status: 200,
                headers: { "content-type": "application/json" },
              },
            );
          }
          if (op === "fetch") {
            return new Response(JSON.stringify(SAMPLE_FETCH_RESULT), {
              status: 200,
              headers: { "content-type": "application/json" },
            });
          }
          if (op === "extract") {
            return new Response(JSON.stringify(SAMPLE_EXTRACT_RESPONSE), {
              status: 200,
              headers: { "content-type": "application/json" },
            });
          }
          return new Response(JSON.stringify(SAMPLE_VERSION_DETAIL), {
            status: 200,
            headers: { "content-type": "application/json" },
          });
        };

        vi.useFakeTimers();
        try {
          const client = new Bathyal({
            apiKey: "bth_key",
            maxRetries: 2,
            fetch: mockFetch,
          });
          const promise =
            op === "search"
              ? client.search({ query: "test" })
              : op === "fetch"
                ? client.fetch({ url: "http://example.onion" })
                : op === "extract"
                  ? client.extract({ version_id: 101 })
                  : op === "getVersion"
                    ? client.getVersion(101)
                    : client.deleteMonitor(SAMPLE_MONITOR.id);
          await vi.runAllTimersAsync();
          await promise;
          expect(attempts).toBe(2);
        } finally {
          vi.useRealTimers();
        }
      }
    }
  });

  it("NEVER retries 502 or 504 even on fetch, extract, search, or GET", async () => {
    for (const status of [502, 504]) {
      let attempts = 0;
      const mockFetch: typeof globalThis.fetch = async () => {
        attempts += 1;
        return new Response(JSON.stringify({ error: `upstream ${status}` }), {
          status,
          headers: { "content-type": "application/json" },
        });
      };
      const client = new Bathyal({
        apiKey: "bth_key",
        maxRetries: 2,
        fetch: mockFetch,
      });
      await expect(
        client.fetch({ url: "http://example.onion" }),
      ).rejects.toBeInstanceOf(ServerError);
      expect(attempts).toBe(1);

      attempts = 0;
      await expect(
        client.extract({ url: "http://example.onion" }),
      ).rejects.toBeInstanceOf(ServerError);
      expect(attempts).toBe(1);

      attempts = 0;
      await expect(client.search({ query: "x" })).rejects.toBeInstanceOf(
        ServerError,
      );
      expect(attempts).toBe(1);

      attempts = 0;
      await expect(client.listMonitors()).rejects.toBeInstanceOf(ServerError);
      expect(attempts).toBe(1);
    }
  });

  it("NEVER retries non-idempotent POST/PATCH operations on 500, 503, or connection errors", async () => {
    const nonIdempotentCalls = [
      (c: Bathyal) =>
        c.createMonitor({ kind: "domain", pattern: "example.com" }),
      (c: Bathyal) => c.updateMonitor(SAMPLE_MONITOR.id, { status: "paused" }),
      (c: Bathyal) => c.rotateMonitorSecret(SAMPLE_MONITOR.id),
      (c: Bathyal) => c.testMonitorWebhook(SAMPLE_MONITOR.id),
      (c: Bathyal) => c.redeliverHit(SAMPLE_MONITOR.id, SAMPLE_HIT.id),
    ];

    for (const invoke of nonIdempotentCalls) {
      let attempts = 0;
      const fail500: typeof globalThis.fetch = async () => {
        attempts += 1;
        return new Response(JSON.stringify({ error: "boom" }), {
          status: 500,
          headers: { "content-type": "application/json" },
        });
      };
      const client500 = new Bathyal({
        apiKey: "bth_key",
        maxRetries: 2,
        fetch: fail500,
      });
      await expect(invoke(client500)).rejects.toBeInstanceOf(ServerError);
      expect(attempts).toBe(1);

      attempts = 0;
      const failConn: typeof globalThis.fetch = async () => {
        attempts += 1;
        throw new TypeError("fetch failed");
      };
      const clientConn = new Bathyal({
        apiKey: "bth_key",
        maxRetries: 2,
        fetch: failConn,
      });
      await expect(invoke(clientConn)).rejects.toBeInstanceOf(ConnectionError);
      expect(attempts).toBe(1);
    }
  });

  it("retries connection errors on idempotent read operations", async () => {
    let attempts = 0;
    const mockFetch: typeof globalThis.fetch = async () => {
      attempts += 1;
      if (attempts === 1) {
        throw new TypeError("socket hang up");
      }
      return new Response(JSON.stringify({ monitors: [] }), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    };
    vi.useFakeTimers();
    try {
      const client = new Bathyal({
        apiKey: "bth_key",
        maxRetries: 2,
        fetch: mockFetch,
      });
      const promise = client.listMonitors();
      await vi.runAllTimersAsync();
      const res = await promise;
      expect(res.monitors).toEqual([]);
      expect(attempts).toBe(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("honors Retry-After: 120 without capping sleep to 60s", async () => {
    let attempts = 0;
    const mockFetch: typeof globalThis.fetch = async () => {
      attempts += 1;
      if (attempts === 1) {
        return new Response(JSON.stringify({ error: "slow down" }), {
          status: 429,
          headers: {
            "content-type": "application/json",
            "retry-after": "120",
          },
        });
      }
      return new Response(JSON.stringify({ monitors: [] }), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    };

    vi.useFakeTimers();
    try {
      const client = new Bathyal({
        apiKey: "bth_key",
        maxRetries: 1,
        fetch: mockFetch,
      });
      const promise = client.listMonitors();
      await vi.advanceTimersByTimeAsync(119_999);
      expect(attempts).toBe(1);
      await vi.advanceTimersByTimeAsync(1);
      const res = await promise;
      expect(res.monitors).toEqual([]);
      expect(attempts).toBe(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("honors Retry-After: 120 on extract without capping sleep to 60s", async () => {
    let attempts = 0;
    const mockFetch: typeof globalThis.fetch = async () => {
      attempts += 1;
      if (attempts === 1) {
        return new Response(JSON.stringify({ error: "slow down" }), {
          status: 429,
          headers: {
            "content-type": "application/json",
            "retry-after": "120",
          },
        });
      }
      return new Response(JSON.stringify(SAMPLE_EXTRACT_RESPONSE), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    };

    vi.useFakeTimers();
    try {
      const client = new Bathyal({
        apiKey: "bth_key",
        maxRetries: 1,
        fetch: mockFetch,
      });
      const promise = client.extract({ version_id: 101 });
      await vi.advanceTimersByTimeAsync(119_999);
      expect(attempts).toBe(1);
      await vi.advanceTimersByTimeAsync(1);
      const res = await promise;
      expect(res.version_id).toBe(101);
      expect(attempts).toBe(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("honors Retry-After: 120 on 503 without capping sleep", async () => {
    let attempts = 0;
    const mockFetch: typeof globalThis.fetch = async () => {
      attempts += 1;
      if (attempts === 1) {
        return new Response(
          JSON.stringify({ error: "service temporarily unavailable" }),
          {
            status: 503,
            headers: {
              "content-type": "application/json",
              "retry-after": "120",
            },
          },
        );
      }
      return new Response(JSON.stringify(SAMPLE_EXTRACT_RESPONSE), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    };

    vi.useFakeTimers();
    try {
      const client = new Bathyal({
        apiKey: "bth_key",
        maxRetries: 1,
        fetch: mockFetch,
      });
      const promise = client.extract({ version_id: 101 });
      await vi.advanceTimersByTimeAsync(119_999);
      expect(attempts).toBe(1);
      await vi.advanceTimersByTimeAsync(1);
      const res = await promise;
      expect(res.version_id).toBe(101);
      expect(attempts).toBe(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("NEVER retries 200 OK non-JSON body parse failures and throws BathyalError", async () => {
    let attempts = 0;
    const mockFetch: typeof globalThis.fetch = async () => {
      attempts += 1;
      return new Response("<html><body>Service Maintenance</body></html>", {
        status: 200,
        headers: {
          "content-type": "text/html",
          "x-request-id": "req-html-200",
        },
      });
    };

    vi.useFakeTimers();
    try {
      const client = new Bathyal({
        apiKey: "bth_key",
        maxRetries: 2,
        fetch: mockFetch,
      });
      const settled = client.search({ query: "example.com" }).then(
        () => null,
        (err: unknown) => err,
      );
      await vi.runAllTimersAsync();
      const err = await settled;

      expect(attempts).toBe(1);
      expect(err).toBeInstanceOf(BathyalError);
      expect(err).not.toBeInstanceOf(ConnectionError);
      const bathyalErr = err as BathyalError;
      expect(bathyalErr.status).toBe(200);
      expect(bathyalErr.requestId).toBe("req-html-200");
      expect(bathyalErr.message).toContain("Service Maintenance");
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("Pagination iterators", () => {
  it("searchIter paginates lazily, stops at maxItems, and never over-fetches", async () => {
    const requests: Array<{ cursor?: string; limit?: number }> = [];
    const mockFetch: typeof globalThis.fetch = async (input) => {
      const req = input as Request;
      const body = (await req.json()) as { cursor?: string; limit?: number };
      requests.push(body);
      if (!body.cursor) {
        return new Response(
          JSON.stringify({
            results: [
              { ...SAMPLE_SEARCH_RESULT, version_id: 1 },
              { ...SAMPLE_SEARCH_RESULT, version_id: 2 },
            ],
            cursor: "page2",
          }),
          { status: 200, headers: { "content-type": "application/json" } },
        );
      }
      if (body.cursor === "page2") {
        return new Response(
          JSON.stringify({
            results: [
              { ...SAMPLE_SEARCH_RESULT, version_id: 3 },
              { ...SAMPLE_SEARCH_RESULT, version_id: 4 },
            ],
            cursor: "page3",
          }),
          { status: 200, headers: { "content-type": "application/json" } },
        );
      }
      throw new Error("should not over-fetch page 3");
    };

    const client = new Bathyal({ apiKey: "bth_key", fetch: mockFetch });
    const ids: number[] = [];
    for await (const item of client.searchIter({
      query: "leak",
      maxItems: 3,
      limit: 2,
    })) {
      ids.push(item.version_id);
    }
    expect(ids).toEqual([1, 2, 3]);
    expect(requests).toHaveLength(2);
    expect(requests[0]?.limit).toBe(2);
    expect(requests[1]?.cursor).toBe("page2");
    expect(requests[1]?.limit).toBe(1);
  });

  it("searchIter stops lazily on early break without fetching next page", async () => {
    let fetches = 0;
    const mockFetch: typeof globalThis.fetch = async () => {
      fetches += 1;
      return new Response(
        JSON.stringify({
          results: [
            { ...SAMPLE_SEARCH_RESULT, version_id: 1 },
            { ...SAMPLE_SEARCH_RESULT, version_id: 2 },
          ],
          cursor: "page2",
        }),
        { status: 200, headers: { "content-type": "application/json" } },
      );
    };
    const client = new Bathyal({ apiKey: "bth_key", fetch: mockFetch });
    for await (const item of client.searchIter({
      query: "leak",
      maxItems: 10,
    })) {
      expect(item.version_id).toBe(1);
      break;
    }
    expect(fetches).toBe(1);
  });

  it("listHitsIter and listMonitorHitsIter paginate and honor maxItems", async () => {
    let calls = 0;
    const mockFetch: typeof globalThis.fetch = async (input) => {
      calls += 1;
      const url = new URL((input as Request).url);
      const cursor = url.searchParams.get("cursor");
      if (!cursor) {
        return new Response(
          JSON.stringify({
            hits: [{ ...SAMPLE_HIT, version_id: 10 }],
            cursor: "c2",
          }),
          { status: 200, headers: { "content-type": "application/json" } },
        );
      }
      return new Response(
        JSON.stringify({
          hits: [{ ...SAMPLE_HIT, version_id: 20 }],
          cursor: null,
        }),
        { status: 200, headers: { "content-type": "application/json" } },
      );
    };

    const client = new Bathyal({ apiKey: "bth_key", fetch: mockFetch });
    const hits: number[] = [];
    for await (const hit of client.listHitsIter({ maxItems: 5 })) {
      hits.push(hit.version_id);
    }
    expect(hits).toEqual([10, 20]);
    expect(calls).toBe(2);

    calls = 0;
    const monHits: number[] = [];
    for await (const hit of client.listMonitorHitsIter(SAMPLE_MONITOR.id, {
      maxItems: 1,
    })) {
      monHits.push(hit.version_id);
    }
    expect(monHits).toEqual([10]);
    expect(calls).toBe(1);
  });

  it("handles maxItems=0 without requests and rejects negative maxItems", async () => {
    let calls = 0;
    const mockFetch: typeof globalThis.fetch = async () => {
      calls += 1;
      return new Response(JSON.stringify({ results: [], cursor: null }), {
        status: 200,
      });
    };
    const client = new Bathyal({ apiKey: "bth_key", fetch: mockFetch });
    const items: unknown[] = [];
    for await (const item of client.searchIter({ query: "x", maxItems: 0 })) {
      items.push(item);
    }
    expect(items).toEqual([]);
    expect(calls).toBe(0);

    await expect(async () => {
      for await (const _ of client.searchIter({ query: "x", maxItems: -1 })) {
        // unreachable
      }
    }).rejects.toThrow(RangeError);
  });
});
