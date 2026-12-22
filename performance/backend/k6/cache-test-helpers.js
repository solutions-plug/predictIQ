// Pure helpers for cache-test.js. No k6 imports, so they can be unit tested
// with `node --test` (see cache-test-helpers.test.mjs).

/**
 * The single response header the cache test reads to decide hit vs miss.
 * Override with the CACHE_STATUS_HEADER environment variable if the API
 * exposes its cache status under a different name.
 */
export const DEFAULT_CACHE_STATUS_HEADER = 'X-Cache';

/** Target hit rate, in percent, for the low-cache-hit-rate runbook. */
export const CACHE_HIT_RATE_TARGET = 80;

/** Values of the cache status header that count as a hit (case-insensitive). */
const HIT_VALUES = ['hit', 'stale', 'revalidated'];

/** Resolve the header name from an env map, falling back to the default. */
export function cacheStatusHeaderName(env = {}) {
  const fromEnv = typeof env.CACHE_STATUS_HEADER === 'string' ? env.CACHE_STATUS_HEADER.trim() : '';
  return fromEnv || DEFAULT_CACHE_STATUS_HEADER;
}

/** Case-insensitive header lookup. Returns undefined when the header is absent. */
export function getHeader(headers, name) {
  if (!headers) return undefined;
  const wanted = name.toLowerCase();
  for (const key of Object.keys(headers)) {
    if (key.toLowerCase() === wanted) return headers[key];
  }
  return undefined;
}

/**
 * Classify a response from the cache status header only.
 *
 * Returns `true` for a hit, `false` for a miss, and `null` when the header is
 * missing so the caller can fail the check instead of counting a miss.
 * Other headers such as `Age` are deliberately ignored: any proxied response
 * can carry `Age`, so it says nothing about the API's own cache.
 */
export function isCacheHit(headers, headerName = DEFAULT_CACHE_STATUS_HEADER) {
  const value = getHeader(headers, headerName);
  if (value === undefined || value === null || String(value).trim() === '') return null;
  const status = String(value).trim().toLowerCase().split(/[\s;,]/)[0];
  return HIT_VALUES.includes(status);
}

/** Summarise hit/miss counters into the figures reported by handleSummary. */
export function computeCacheHitSummary(hits, misses, target = CACHE_HIT_RATE_TARGET) {
  const total = hits + misses;
  const hitRate = total > 0 ? (hits / total) * 100 : 0;
  return { total, hitRate, passed: total > 0 && hitRate > target };
}
