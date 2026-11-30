export interface BathyalErrorOptions {
  status?: number | null;
  requestId?: string | null;
  cause?: unknown;
}

export class BathyalError extends Error {
  readonly status: number | null;
  readonly requestId: string | null;

  constructor(message: string, options: BathyalErrorOptions = {}) {
    super(
      message,
      options.cause !== undefined ? { cause: options.cause } : undefined,
    );
    this.name = new.target.name;
    this.status = options.status ?? null;
    this.requestId = options.requestId ?? null;
    Object.setPrototypeOf(this, new.target.prototype);
  }
}

export class AuthenticationError extends BathyalError {}
export class InsufficientBalanceError extends BathyalError {}
export class ForbiddenError extends BathyalError {}
export class NotFoundError extends BathyalError {}
export class ConflictError extends BathyalError {}
export class InvalidRequestError extends BathyalError {}
export class ServerError extends BathyalError {}
export class ConnectionError extends BathyalError {}
export class TimeoutError extends BathyalError {}
export class WebhookSignatureError extends BathyalError {}

export interface RateLimitErrorOptions extends BathyalErrorOptions {
  retryAfter?: number | null;
}

export class RateLimitError extends BathyalError {
  readonly retryAfter: number | null;

  constructor(message: string, options: RateLimitErrorOptions = {}) {
    super(message, options);
    this.retryAfter = options.retryAfter ?? null;
  }
}

export function parseRetryAfter(headerValue: string | null): number | null {
  if (!headerValue) {
    return null;
  }
  const trimmed = headerValue.trim();
  if (!trimmed) {
    return null;
  }
  if (/^\d+(?:\.\d+)?$/.test(trimmed)) {
    const seconds = Number(trimmed);
    return Number.isFinite(seconds) && seconds >= 0 ? seconds : null;
  }
  const parsedDate = Date.parse(trimmed);
  if (!Number.isNaN(parsedDate)) {
    return Math.max(0, (parsedDate - Date.now()) / 1000);
  }
  return null;
}

function extractErrorMessage(status: number, body: unknown): string {
  if (
    typeof body === "object" &&
    body !== null &&
    "error" in body &&
    typeof (body as { error?: unknown }).error === "string"
  ) {
    const message = (body as { error: string }).error.trim();
    if (message.length > 0) {
      return message;
    }
  }
  if (typeof body === "string") {
    const trimmed = body.trim();
    if (trimmed.length > 0) {
      return trimmed;
    }
  }
  return `HTTP ${status}`;
}

export function createErrorFromResponse(
  status: number,
  body: unknown,
  headers: Headers,
): BathyalError {
  const message = extractErrorMessage(status, body);
  const requestId = headers.get("x-request-id");
  const baseOptions: BathyalErrorOptions = { status, requestId };

  switch (status) {
    case 400:
    case 413:
    case 415:
    case 422:
      return new InvalidRequestError(message, baseOptions);
    case 401:
      return new AuthenticationError(message, baseOptions);
    case 402:
      return new InsufficientBalanceError(message, baseOptions);
    case 403:
      return new ForbiddenError(message, baseOptions);
    case 404:
      return new NotFoundError(message, baseOptions);
    case 409:
      return new ConflictError(message, baseOptions);
    case 429:
      return new RateLimitError(message, {
        ...baseOptions,
        retryAfter: parseRetryAfter(headers.get("retry-after")),
      });
    default:
      if (status >= 500) {
        return new ServerError(message, baseOptions);
      }
      return new BathyalError(message, baseOptions);
  }
}
