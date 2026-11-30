import createClient, { type Client } from "openapi-fetch";
import {
  AuthenticationError,
  BathyalError,
  ConnectionError,
  RateLimitError,
  TimeoutError,
  createErrorFromResponse,
} from "./errors.js";
import type {
  BathyalOptions,
  CreateMonitorRequest,
  CreateMonitorResponse,
  FetchRequest,
  FetchResult,
  Hit,
  HitsResponse,
  ListHitsIterParams,
  ListHitsParams,
  ListMonitorHitsIterParams,
  ListMonitorHitsParams,
  MonitorsResponse,
  RequestOptions,
  RotateSecretResponse,
  SearchIterParams,
  SearchRequest,
  SearchResponse,
  SearchResult,
  TestWebhookResponse,
  UpdateMonitorRequest,
  UpdateMonitorResponse,
  VersionDetail,
  paths,
} from "./types.js";
import { SDK_VERSION } from "./version.js";

const DEFAULT_BASE_URL = "https://api.bathyal.ai";
const DEFAULT_TIMEOUT_MS = 70_000;
const DEFAULT_MAX_RETRIES = 2;
const INITIAL_BACKOFF_MS = 500;
const MAX_BACKOFF_MS = 8_000;
const MAX_RETRY_AFTER_MS = 60_000;
const MAX_PAGE_LIMIT = 100;

function readEnvApiKey(): string | undefined {
  if (typeof process === "undefined" || !process.env) {
    return undefined;
  }
  return process.env.BATHYAL_API_KEY;
}

function validateMaxItems(maxItems: number): void {
  if (!Number.isInteger(maxItems) || maxItems < 0) {
    throw new RangeError("maxItems must be a non-negative integer");
  }
}

function backoffDelayMs(attempt: number): number {
  return Math.min(INITIAL_BACKOFF_MS * 2 ** attempt, MAX_BACKOFF_MS);
}

function sleep(ms: number, signal?: AbortSignal): Promise<void> {
  if (ms <= 0) {
    return Promise.resolve();
  }
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(new ConnectionError("Request aborted", { cause: signal.reason }));
      return;
    }
    const onAbort = () => {
      clearTimeout(timer);
      reject(new ConnectionError("Request aborted", { cause: signal?.reason }));
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", onAbort);
      resolve();
    }, ms);
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}

function shouldRetryStatus(status: number, idempotent: boolean): boolean {
  if (status === 429) {
    return true;
  }
  if (status === 502 || status === 504) {
    return false;
  }
  if (idempotent && (status === 500 || status === 503)) {
    return true;
  }
  return false;
}

interface OpenApiFetchResult<T> {
  data?: T;
  error?: unknown;
  response: Response;
}

export class Bathyal {
  private readonly api: Client<paths>;
  private readonly timeout: number;
  private readonly maxRetries: number;

  constructor(options: BathyalOptions = {}) {
    const apiKey = options.apiKey ?? readEnvApiKey();
    if (!apiKey || apiKey.trim().length === 0) {
      throw new AuthenticationError(
        "Missing Bathyal API key. Pass apiKey or set BATHYAL_API_KEY.",
      );
    }

    const baseUrl = (options.baseUrl ?? DEFAULT_BASE_URL).replace(/\/+$/, "");
    const timeout = options.timeout ?? DEFAULT_TIMEOUT_MS;
    if (!Number.isFinite(timeout) || timeout <= 0) {
      throw new RangeError("timeout must be a positive number of milliseconds");
    }
    const maxRetries = options.maxRetries ?? DEFAULT_MAX_RETRIES;
    if (!Number.isInteger(maxRetries) || maxRetries < 0) {
      throw new RangeError("maxRetries must be a non-negative integer");
    }

    this.timeout = timeout;
    this.maxRetries = maxRetries;
    this.api = createClient<paths>({
      baseUrl,
      fetch: options.fetch,
      headers: {
        Authorization: `Bearer ${apiKey}`,
        "User-Agent": `bathyal-ts/${SDK_VERSION}`,
      },
    });
  }

  private async execute<T>(
    idempotent: boolean,
    call: (signal: AbortSignal) => Promise<OpenApiFetchResult<T>>,
    userSignal?: AbortSignal,
  ): Promise<T> {
    for (let attempt = 0; attempt <= this.maxRetries; attempt++) {
      if (userSignal?.aborted) {
        throw new ConnectionError("Request aborted", {
          cause: userSignal.reason,
        });
      }

      const controller = new AbortController();
      let timedOut = false;
      const timer = setTimeout(() => {
        timedOut = true;
        controller.abort();
      }, this.timeout);
      const onUserAbort = () => controller.abort(userSignal?.reason);
      userSignal?.addEventListener("abort", onUserAbort, { once: true });

      try {
        const result = await call(controller.signal);
        clearTimeout(timer);
        userSignal?.removeEventListener("abort", onUserAbort);

        if (result.response.ok) {
          return result.data as T;
        }

        const error = createErrorFromResponse(
          result.response.status,
          result.error,
          result.response.headers,
        );

        if (
          attempt < this.maxRetries &&
          shouldRetryStatus(result.response.status, idempotent)
        ) {
          const delayMs =
            error instanceof RateLimitError && error.retryAfter !== null
              ? Math.min(error.retryAfter * 1000, MAX_RETRY_AFTER_MS)
              : backoffDelayMs(attempt);
          await sleep(delayMs, userSignal);
          continue;
        }

        throw error;
      } catch (err) {
        clearTimeout(timer);
        userSignal?.removeEventListener("abort", onUserAbort);

        if (err instanceof BathyalError) {
          throw err;
        }

        const isTimeout =
          timedOut || (err instanceof Error && err.name === "TimeoutError");
        const wrapped = isTimeout
          ? new TimeoutError(`Request timed out after ${this.timeout}ms`, {
              cause: err,
            })
          : new ConnectionError(
              err instanceof Error ? err.message : "Network request failed",
              { cause: err },
            );

        if (idempotent && !userSignal?.aborted && attempt < this.maxRetries) {
          await sleep(backoffDelayMs(attempt), userSignal);
          continue;
        }

        throw wrapped;
      }
    }

    throw new BathyalError("Request failed after retries");
  }

  async search(
    request: SearchRequest,
    options?: RequestOptions,
  ): Promise<SearchResponse> {
    return this.execute(
      true,
      (signal) => this.api.POST("/v1/search", { body: request, signal }),
      options?.signal,
    );
  }

  async fetch(
    request: FetchRequest,
    options?: RequestOptions,
  ): Promise<FetchResult> {
    return this.execute(
      true,
      (signal) => this.api.POST("/v1/fetch", { body: request, signal }),
      options?.signal,
    );
  }

  async getVersion(
    id: number,
    options?: RequestOptions,
  ): Promise<VersionDetail> {
    return this.execute<VersionDetail>(
      true,
      async (signal) => {
        const res = await this.api.GET("/v1/versions/{id}", {
          params: { path: { id } },
          headers: { Accept: "application/json" },
          parseAs: "json",
          signal,
        });
        return {
          data: res.data as VersionDetail | undefined,
          error: res.error,
          response: res.response,
        };
      },
      options?.signal,
    );
  }

  async getVersionMarkdown(
    id: number,
    options?: RequestOptions,
  ): Promise<string> {
    return this.execute<string>(
      true,
      async (signal) => {
        const res = await this.api.GET("/v1/versions/{id}", {
          params: { path: { id } },
          headers: { Accept: "text/markdown" },
          parseAs: "text",
          signal,
        });
        return {
          data: res.data as unknown as string | undefined,
          error: res.error,
          response: res.response,
        };
      },
      options?.signal,
    );
  }

  async createMonitor(
    request: CreateMonitorRequest,
    options?: RequestOptions,
  ): Promise<CreateMonitorResponse> {
    return this.execute(
      false,
      (signal) => this.api.POST("/v1/monitors", { body: request, signal }),
      options?.signal,
    );
  }

  async listMonitors(options?: RequestOptions): Promise<MonitorsResponse> {
    return this.execute(
      true,
      (signal) => this.api.GET("/v1/monitors", { signal }),
      options?.signal,
    );
  }

  async updateMonitor(
    id: string,
    request: UpdateMonitorRequest,
    options?: RequestOptions,
  ): Promise<UpdateMonitorResponse> {
    return this.execute(
      false,
      (signal) =>
        this.api.PATCH("/v1/monitors/{id}", {
          params: { path: { id } },
          body: request,
          signal,
        }),
      options?.signal,
    );
  }

  async deleteMonitor(id: string, options?: RequestOptions): Promise<void> {
    await this.execute<undefined>(
      true,
      (signal) =>
        this.api.DELETE("/v1/monitors/{id}", {
          params: { path: { id } },
          signal,
        }),
      options?.signal,
    );
  }

  async rotateMonitorSecret(
    id: string,
    options?: RequestOptions,
  ): Promise<RotateSecretResponse> {
    return this.execute(
      false,
      (signal) =>
        this.api.POST("/v1/monitors/{id}/rotate-secret", {
          params: { path: { id } },
          signal,
        }),
      options?.signal,
    );
  }

  async testMonitorWebhook(
    id: string,
    options?: RequestOptions,
  ): Promise<TestWebhookResponse> {
    return this.execute(
      false,
      (signal) =>
        this.api.POST("/v1/monitors/{id}/test", {
          params: { path: { id } },
          signal,
        }),
      options?.signal,
    );
  }

  async listMonitorHits(
    id: string,
    params?: ListMonitorHitsParams,
    options?: RequestOptions,
  ): Promise<HitsResponse> {
    return this.execute(
      true,
      (signal) =>
        this.api.GET("/v1/monitors/{id}/hits", {
          params: { path: { id }, query: params },
          signal,
        }),
      options?.signal,
    );
  }

  async listHits(
    params?: ListHitsParams,
    options?: RequestOptions,
  ): Promise<HitsResponse> {
    return this.execute(
      true,
      (signal) =>
        this.api.GET("/v1/hits", {
          params: { query: params },
          signal,
        }),
      options?.signal,
    );
  }

  async redeliverHit(
    monitorId: string,
    hitId: string,
    options?: RequestOptions,
  ): Promise<Hit> {
    return this.execute(
      false,
      (signal) =>
        this.api.POST("/v1/monitors/{id}/hits/{hit_id}/redeliver", {
          params: { path: { id: monitorId, hit_id: hitId } },
          signal,
        }),
      options?.signal,
    );
  }

  async *searchIter(
    params: SearchIterParams,
    options?: RequestOptions,
  ): AsyncGenerator<SearchResult, void, undefined> {
    const {
      maxItems,
      limit: requestedLimit,
      cursor: initialCursor,
      ...rest
    } = params;
    validateMaxItems(maxItems);
    if (maxItems === 0) {
      return;
    }

    let yielded = 0;
    let cursor = initialCursor;

    while (yielded < maxItems) {
      const remaining = maxItems - yielded;
      const pageLimit = Math.min(
        requestedLimit ?? remaining,
        remaining,
        MAX_PAGE_LIMIT,
      );
      const page = await this.search(
        {
          ...rest,
          limit: pageLimit,
          ...(cursor !== undefined ? { cursor } : {}),
        },
        options,
      );

      if (page.results.length === 0) {
        return;
      }

      for (const item of page.results) {
        yield item;
        yielded += 1;
        if (yielded >= maxItems) {
          return;
        }
      }

      if (!page.cursor) {
        return;
      }
      cursor = page.cursor;
    }
  }

  async *listHitsIter(
    params: ListHitsIterParams,
    options?: RequestOptions,
  ): AsyncGenerator<Hit, void, undefined> {
    const {
      maxItems,
      limit: requestedLimit,
      cursor: initialCursor,
      ...rest
    } = params;
    validateMaxItems(maxItems);
    if (maxItems === 0) {
      return;
    }

    let yielded = 0;
    let cursor = initialCursor;

    while (yielded < maxItems) {
      const remaining = maxItems - yielded;
      const pageLimit = Math.min(
        requestedLimit ?? remaining,
        remaining,
        MAX_PAGE_LIMIT,
      );
      const page = await this.listHits(
        {
          ...rest,
          limit: pageLimit,
          ...(cursor !== undefined ? { cursor } : {}),
        },
        options,
      );

      if (page.hits.length === 0) {
        return;
      }

      for (const hit of page.hits) {
        yield hit;
        yielded += 1;
        if (yielded >= maxItems) {
          return;
        }
      }

      if (!page.cursor) {
        return;
      }
      cursor = page.cursor;
    }
  }

  async *listMonitorHitsIter(
    id: string,
    params: ListMonitorHitsIterParams,
    options?: RequestOptions,
  ): AsyncGenerator<Hit, void, undefined> {
    const {
      maxItems,
      limit: requestedLimit,
      cursor: initialCursor,
      ...rest
    } = params;
    validateMaxItems(maxItems);
    if (maxItems === 0) {
      return;
    }

    let yielded = 0;
    let cursor = initialCursor;

    while (yielded < maxItems) {
      const remaining = maxItems - yielded;
      const pageLimit = Math.min(
        requestedLimit ?? remaining,
        remaining,
        MAX_PAGE_LIMIT,
      );
      const page = await this.listMonitorHits(
        id,
        {
          ...rest,
          limit: pageLimit,
          ...(cursor !== undefined ? { cursor } : {}),
        },
        options,
      );

      if (page.hits.length === 0) {
        return;
      }

      for (const hit of page.hits) {
        yield hit;
        yielded += 1;
        if (yielded >= maxItems) {
          return;
        }
      }

      if (!page.cursor) {
        return;
      }
      cursor = page.cursor;
    }
  }
}
