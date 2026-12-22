// Run with: node --test performance/backend/k6/cache-test-helpers.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  DEFAULT_CACHE_STATUS_HEADER,
  cacheStatusHeaderName,
  computeCacheHitSummary,
  getHeader,
  isCacheHit,
} from './cache-test-helpers.js';

test('reads only the configured cache status header', () => {
  assert.equal(isCacheHit({ 'X-Cache': 'HIT' }), true);
  assert.equal(isCacheHit({ 'x-cache': 'miss' }), false);
  assert.equal(isCacheHit({ 'X-Cache': 'HIT from edge' }), true);
  assert.equal(isCacheHit({ 'X-Cache-Status': 'HIT' }, 'X-Cache-Status'), true);
});

test('returns null when the header is absent or blank', () => {
  assert.equal(isCacheHit({}), null);
  assert.equal(isCacheHit(undefined), null);
  assert.equal(isCacheHit({ 'X-Cache': '  ' }), null);
});

test('ignores Age and other cache-ish headers', () => {
  assert.equal(isCacheHit({ Age: '12' }), null);
  assert.equal(isCacheHit({ Age: '12', 'X-Cache-Status': 'HIT' }), null);
});

test('header name defaults to X-Cache and can be overridden from env', () => {
  assert.equal(DEFAULT_CACHE_STATUS_HEADER, 'X-Cache');
  assert.equal(cacheStatusHeaderName({}), 'X-Cache');
  assert.equal(cacheStatusHeaderName({ CACHE_STATUS_HEADER: ' X-Cache-Status ' }), 'X-Cache-Status');
  assert.equal(cacheStatusHeaderName({ CACHE_STATUS_HEADER: '' }), 'X-Cache');
});

test('getHeader is case-insensitive', () => {
  assert.equal(getHeader({ 'X-CACHE': 'HIT' }, 'x-cache'), 'HIT');
});

test('summary computes hit rate against the 80% target', () => {
  assert.deepEqual(computeCacheHitSummary(81, 19), { total: 100, hitRate: 81, passed: true });
  assert.deepEqual(computeCacheHitSummary(80, 20), { total: 100, hitRate: 80, passed: false });
  assert.deepEqual(computeCacheHitSummary(0, 0), { total: 0, hitRate: 0, passed: false });
});
