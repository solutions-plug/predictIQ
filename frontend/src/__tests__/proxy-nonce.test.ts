/**
 * Hermetic tests for the per-request CSP nonce and security headers emitted by
 * frontend/src/proxy.ts.
 *
 * These tests stub the NextRequest and the environment so no server is started.
 * They mirror the CSP directive names in proxy.ts exactly so that any drift in
 * the directive set causes a failure.
 */

import { NextRequest } from 'next/server';

// Stub the runtime API origin before importing the proxy module so that any
// module-level reads of the environment pick up the stubbed value.
const TEST_API_ORIGIN = 'https://api.example.test';
process.env.NEXT_PUBLIC_API_URL = TEST_API_ORIGIN;

import { proxy } from '../proxy';

/**
 * Parse a Content-Security-Policy header value into a map of directive name to
 * its list of source expressions.
 */
function parseCsp(header: string): Map<string, string[]> {
  const directives = new Map<string, string[]>();
  for (const part of header.split(';')) {
    const trimmed = part.trim();
    if (!trimmed) continue;
    const [name, ...sources] = trimmed.split(/\s+/);
    directives.set(name, sources);
  }
  return directives;
}

/**
 * Extract the nonce value from a `'nonce-...'` source expression.
 */
function extractNonce(sources: string[] | undefined): string | undefined {
  if (!sources) return undefined;
  for (const source of sources) {
    const match = /^'nonce-([^']+)'$/.exec(source);
    if (match) return match[1];
  }
  return undefined;
}

function makeRequest(path: string): NextRequest {
  return new NextRequest(`https://app.example.test${path}`);
}

describe('proxy.ts security headers and nonce behaviour', () => {
  it('generates a fresh nonce per request and embeds it in the CSP header', () => {
    const first = proxy(makeRequest('/'));
    const second = proxy(makeRequest('/'));

    const firstCsp = first.headers.get('Content-Security-Policy');
    const secondCsp = second.headers.get('Content-Security-Policy');

    expect(firstCsp).toBeTruthy();
    expect(secondCsp).toBeTruthy();

    const firstDirectives = parseCsp(firstCsp as string);
    const secondDirectives = parseCsp(secondCsp as string);

    const firstNonce = extractNonce(firstDirectives.get('script-src'));
    const secondNonce = extractNonce(secondDirectives.get('script-src'));

    expect(firstNonce).toBeTruthy();
    expect(secondNonce).toBeTruthy();

    // The nonce must not be reused across requests.
    expect(firstNonce).not.toEqual(secondNonce);
  });

  it('includes the runtime API origin in connect-src and img-src', () => {
    const response = proxy(makeRequest('/'));
    const csp = response.headers.get('Content-Security-Policy');
    expect(csp).toBeTruthy();

    const directives = parseCsp(csp as string);

    expect(directives.get('connect-src')).toContain(TEST_API_ORIGIN);
    expect(directives.get('img-src')).toContain(TEST_API_ORIGIN);
  });

  it('mirrors the expected CSP directive set', () => {
    const response = proxy(makeRequest('/'));
    const csp = response.headers.get('Content-Security-Policy');
    expect(csp).toBeTruthy();

    const directives = parseCsp(csp as string);

    // Directive names must match proxy.ts exactly so drift is caught.
    expect(directives.has('default-src')).toBe(true);
    expect(directives.has('script-src')).toBe(true);
    expect(directives.has('style-src')).toBe(true);
    expect(directives.has('img-src')).toBe(true);
    expect(directives.has('font-src')).toBe(true);
    expect(directives.has('connect-src')).toBe(true);
    expect(directives.has('frame-ancestors')).toBe(true);
    expect(directives.has('base-uri')).toBe(true);
    expect(directives.has('form-action')).toBe(true);
    expect(directives.has('object-src')).toBe(true);
  });

  it('does not duplicate the static headers defined in next.config.js', () => {
    const response = proxy(makeRequest('/'));

    // These headers are emitted by next.config.js and must not be duplicated by
    // the proxy response.
    const staticHeaders = [
      'X-Content-Type-Options',
      'X-Frame-Options',
      'Referrer-Policy',
      'Permissions-Policy',
      'Strict-Transport-Security',
    ];

    for (const header of staticHeaders) {
      expect(response.headers.get(header)).toBeNull();
    }
  });
});