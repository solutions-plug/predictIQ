import http from 'k6/http';
import { check } from 'k6';
import { Counter, Rate } from 'k6/metrics';
import { getThresholdsForTest } from './slo-thresholds.js';
import {
  isCacheHit,
  computeCacheHitSummary,
  cacheStatusHeaderName,
  CACHE_HIT_RATE_TARGET,
} from './cache-test-helpers.js';

const cacheHits = new Counter('cache_hits');
const cacheMisses = new Counter('cache_misses');
const cacheHeaderMissing = new Counter('cache_header_missing');
const cacheHitRate = new Rate('cache_hit_rate');

export const options = {
  vus: 50,
  duration: '2m',
  thresholds: getThresholdsForTest('cache'),
};

const BASE_URL = __ENV.API_URL || 'http://localhost:8080';
// The one header treated as the source of truth for hit/miss.
const CACHE_STATUS_HEADER = cacheStatusHeaderName(__ENV);

export { isCacheHit, computeCacheHitSummary, CACHE_HIT_RATE_TARGET };

export default function () {
  // Request same market multiple times to test caching
  const marketId = Math.floor(Math.random() * 10) + 1;  // Only 10 markets to increase cache hits

  const res = http.get(`${BASE_URL}/api/v1/markets/${marketId}`, {
    tags: { endpoint: 'markets', market_id: marketId },
  });

  // null means the header is absent: fail the check rather than count a miss,
  // so a renamed or dropped header is caught instead of skewing the hit rate.
  const cacheHit = isCacheHit(res.headers, CACHE_STATUS_HEADER);

  if (cacheHit === null) {
    cacheHeaderMissing.add(1);
  } else if (cacheHit) {
    cacheHits.add(1);
    cacheHitRate.add(1);
  } else {
    cacheMisses.add(1);
    cacheHitRate.add(0);
  }

  check(res, {
    'status is 200 or 404': (r) => r.status === 200 || r.status === 404,
    [`${CACHE_STATUS_HEADER} header present`]: () => cacheHit !== null,
    'response time < 100ms for cache hit': (r) => cacheHit !== true || r.timings.duration < 100,
  });
}

export function handleSummary(data) {
  const count = (name) => (data.metrics[name] && data.metrics[name].values.count) || 0;
  const hits = count('cache_hits');
  const misses = count('cache_misses');
  const missing = count('cache_header_missing');
  const { total, hitRate, passed } = computeCacheHitSummary(hits, misses);

  console.log(`\nCache Performance:`);
  console.log(`Cache status header: ${CACHE_STATUS_HEADER}`);
  console.log(`Total Requests: ${total + missing}`);
  console.log(`Cache Hits: ${hits} (${hitRate.toFixed(2)}%)`);
  console.log(`Cache Misses: ${misses} (${(total > 0 ? 100 - hitRate : 0).toFixed(2)}%)`);
  console.log(`Missing ${CACHE_STATUS_HEADER} header: ${missing}`);
  console.log(
    `Target: >${CACHE_HIT_RATE_TARGET}% hit rate - ${passed && missing === 0 ? 'PASS' : 'FAIL'}` +
      (missing > 0 ? ` (${missing} responses had no ${CACHE_STATUS_HEADER} header)` : ''),
  );

  return {
    'backend/reports/cache-test-summary.json': JSON.stringify(data),
  };
}
