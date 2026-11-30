import type { components, operations, paths } from "./generated/schema.js";

export type { components, operations, paths };

export type CreateMonitorRequest =
  components["schemas"]["CreateMonitorRequest"];
export type CreateMonitorResponse =
  components["schemas"]["CreateMonitorResponse"];
export type CredentialExposure = components["schemas"]["CredentialExposure"];
export type ErrorResponse = components["schemas"]["ErrorResponse"];
export type ExcerptsConfig = components["schemas"]["ExcerptsConfig"];
export type ExtractMethod = components["schemas"]["ExtractMethod"];
export type ExtractRequest = components["schemas"]["ExtractRequest"];
export type ExtractResponse = components["schemas"]["ExtractResponse"];
export type ExtractType = components["schemas"]["ExtractType"];
export type ExtractionMeta = components["schemas"]["ExtractionMeta"];
export type FetchRequest = components["schemas"]["FetchRequest"];
export type FetchResult = components["schemas"]["FetchResult"];
export type Hit = components["schemas"]["Hit"];
export type HitDeliveryStatus = components["schemas"]["HitDeliveryStatus"];
export type HitsResponse = components["schemas"]["HitsResponse"];
export type Identifier = components["schemas"]["Identifier"];
export type Indicator = components["schemas"]["Indicator"];
export type IndicatorKind = components["schemas"]["IndicatorKind"];
export type Listing = components["schemas"]["Listing"];
export type Monitor = components["schemas"]["Monitor"];
export type MonitorDeliverySummary =
  components["schemas"]["MonitorDeliverySummary"];
export type MonitorFilters = components["schemas"]["MonitorFilters"];
export type MonitorKind = components["schemas"]["MonitorKind"];
export type MonitorStatus = components["schemas"]["MonitorStatus"];
export type MonitorsResponse = components["schemas"]["MonitorsResponse"];
export type MutableMonitorStatus =
  components["schemas"]["MutableMonitorStatus"];
export type Network = components["schemas"]["Network"];
export type PlannedIdentifier = components["schemas"]["PlannedIdentifier"];
export type Post = components["schemas"]["Post"];
export type RotateSecretResponse =
  components["schemas"]["RotateSecretResponse"];
export type SearchMode = components["schemas"]["SearchMode"];
export type SearchPlan = components["schemas"]["SearchPlan"];
export type SearchRequest = components["schemas"]["SearchRequest"];
export type SearchResponse = components["schemas"]["SearchResponse"];
export type SearchResult = components["schemas"]["SearchResult"];
export type SiteKind = components["schemas"]["SiteKind"];
export type TestWebhookResponse = components["schemas"]["TestWebhookResponse"];
export type UpdateMonitorRequest =
  components["schemas"]["UpdateMonitorRequest"];
export type UpdateMonitorResponse =
  components["schemas"]["UpdateMonitorResponse"];
export type VersionDetail = components["schemas"]["VersionDetail"];
export type VersionIdentifier = components["schemas"]["VersionIdentifier"];
export type VersionSummary = components["schemas"]["VersionSummary"];
export type Victim = components["schemas"]["Victim"];
export type WebhookHit = components["schemas"]["WebhookHit"];
export type WebhookTest = components["schemas"]["WebhookTest"];

export type ListHitsParams = NonNullable<
  operations["list_hits"]["parameters"]["query"]
>;
export type ListMonitorHitsParams = NonNullable<
  operations["list_monitor_hits"]["parameters"]["query"]
>;

export interface BathyalOptions {
  apiKey?: string;
  baseUrl?: string;
  /** Request timeout in milliseconds. Defaults to 70_000 (70s) to accommodate live Tor fetches. */
  timeout?: number;
  /** Maximum number of automatic retries for retryable errors. Defaults to 2. */
  maxRetries?: number;
  /** Custom fetch implementation for runtimes or testing. */
  fetch?: typeof globalThis.fetch;
}

export interface RequestOptions {
  signal?: AbortSignal;
}

export type SearchIterParams = SearchRequest & {
  /** Maximum total results to yield across all pages. Required because each search page is billed. */
  maxItems: number;
};

export type ListHitsIterParams = ListHitsParams & {
  /** Maximum total hits to yield across all pages. */
  maxItems: number;
};

export type ListMonitorHitsIterParams = ListMonitorHitsParams & {
  /** Maximum total hits to yield across all pages. */
  maxItems: number;
};
