import { api, ApiError } from '../public-client';
import { api as adminApi } from '../admin-client';
import { apiCache } from '../cache';
import {
  newsletterSubscribeSchema,
  emailRequestSchema,
  placeBetSchema,
  createMarketSchema,
  __contract,
} from '../requestSchemas';

/**
 * #1341 — outgoing request bodies are validated against the generated-schema
 * contract before the request is sent, so a malformed body fails a local
 * assertion instead of producing a raw 400 from the server.
 */

describe('request body schemas', () => {
  it('module-level contract holds (z.infer matches components[schemas])', () => {
    // `__contract` only type-checks when every schema still matches its
    // generated type; this asserts the runtime value too.
    expect(__contract).toEqual([
      [true, true],
      [true, true],
      [true, true],
    ]);
  });

  it('accepts a body with only the required fields', () => {
    expect(newsletterSubscribeSchema.safeParse({ email: 'a@b.com' }).success).toBe(true);
  });

  it('does not reject a legitimately-optional field being present or absent', () => {
    expect(newsletterSubscribeSchema.safeParse({ email: 'a@b.com', source: 'footer' }).success).toBe(true);
    expect(newsletterSubscribeSchema.safeParse({ email: 'a@b.com' }).success).toBe(true);
  });

  it('does not reject an unknown extra field (loose mode / forward-compat)', () => {
    expect(newsletterSubscribeSchema.safeParse({ email: 'a@b.com', utm: 'x' }).success).toBe(true);
    expect(emailRequestSchema.safeParse({ email: 'a@b.com', note: 'x' }).success).toBe(true);
  });

  it('rejects a malformed email', () => {
    expect(newsletterSubscribeSchema.safeParse({ email: 'not-an-email' }).success).toBe(false);
  });

  it('rejects an invalid placeBet body', () => {
    expect(placeBetSchema.safeParse({ wallet: 'GABC', outcome: -1, amount: '10' }).success).toBe(false);
    expect(placeBetSchema.safeParse({ wallet: 'GABC', outcome: 1, amount: 'lots' }).success).toBe(false);
    expect(placeBetSchema.safeParse({ wallet: 'GABC', outcome: 1, amount: '10.5' }).success).toBe(true);
  });
});

describe('boundary validation in the client', () => {
  const originalFetch = global.fetch;
  const originalEnv = process.env.NEXT_PUBLIC_API_URL;

  beforeEach(() => {
    process.env.NEXT_PUBLIC_API_URL = 'http://localhost:3001';
    apiCache.clear();
    // A server that would answer every request with a raw 400.
    global.fetch = jest.fn().mockResolvedValue({
      ok: false,
      status: 400,
      statusText: 'Bad Request',
      json: async () => ({ message: 'validation failed' }),
    });
  });

  afterEach(() => {
    jest.restoreAllMocks();
    process.env.NEXT_PUBLIC_API_URL = originalEnv;
    global.fetch = originalFetch;
  });

  it('rejects a malformed newsletterSubscribe body locally, without calling fetch', async () => {
    await expect(
      api.newsletterSubscribe({ email: 'nope' }),
    ).rejects.toMatchObject({ code: 'CLIENT_VALIDATION_ERROR' });

    expect(global.fetch).not.toHaveBeenCalled();
  });

  it('sends a well-formed body through to the network', async () => {
    global.fetch = jest.fn().mockResolvedValue({
      ok: true,
      text: async () => JSON.stringify({ success: true, message: 'ok' }),
    });

    await api.newsletterSubscribe({ email: 'valid@example.com', source: 'hero' });
    expect(global.fetch).toHaveBeenCalledTimes(1);
  });

  it('surfaces the failing field in the error message', async () => {
    await expect(
      api.newsletterSubscribe({ email: 'nope' }),
    ).rejects.toThrow(/email/);
  });

  // #2078 — every write wrapper carrying a schema rejects an invalid body
  // before any fetch call, and passes a valid body through unchanged.
  const validCreateMarketBody = {
    creator: 'GABC',
    description: 'Will it rain?',
    options: ['Yes', 'No'],
    deadline: 1_900_000_000,
    resolution_deadline: 1_900_100_000,
    oracle_config: {
      oracle_address: 'GORACLE',
      feed_id: 'XLM/USD',
      max_staleness_seconds: 60,
      max_confidence_bps: 100,
    },
    tier: 'Basic' as const,
    native_token: 'GTOKEN',
    parent_id: 0,
    parent_outcome_idx: 0,
  };

  const okFetch = () =>
    (global.fetch = jest.fn().mockResolvedValue({
      ok: true,
      text: async () => JSON.stringify({ success: true, message: 'ok' }),
    }));

  it.each([
    ['newsletterUnsubscribe', () => api.newsletterUnsubscribe('nope')],
    ['newsletterGdprRequestToken', () => api.newsletterGdprRequestToken({ email: 'nope' })],
    ['newsletterGdprExport', () => api.newsletterGdprExport({ email: 'nope', token: 't' })],
    ['newsletterGdprDelete', () => api.newsletterGdprDelete('nope')],
    ['emailSendTest', () => adminApi.emailSendTest({ recipient: 'nope', template_name: 'welcome' })],
    ['placeBet', () => adminApi.placeBet({ wallet: 'GABC', outcome: -1, amount: '10' })],
    ['createMarket', () => adminApi.createMarket({ ...validCreateMarketBody, options: ['only'] })],
  ])('%s rejects an invalid body without calling fetch', async (_name, call) => {
    await expect(call()).rejects.toMatchObject({ code: 'CLIENT_VALIDATION_ERROR' });
    expect(global.fetch).not.toHaveBeenCalled();
  });

  it.each([
    ['newsletterUnsubscribe', () => api.newsletterUnsubscribe('a@b.com')],
    ['newsletterGdprRequestToken', () => api.newsletterGdprRequestToken({ email: 'a@b.com' })],
    ['newsletterGdprExport', () => api.newsletterGdprExport({ email: 'a@b.com', token: 't' })],
    ['newsletterGdprDelete', () => api.newsletterGdprDelete('a@b.com')],
    ['emailSendTest', () => adminApi.emailSendTest({ recipient: 'a@b.com', template_name: 'welcome' })],
    ['placeBet', () => adminApi.placeBet({ wallet: 'GABC', outcome: 1, amount: '10.5' })],
    ['createMarket', () => adminApi.createMarket(validCreateMarketBody)],
  ])('%s sends a valid body through unchanged', async (_name, call) => {
    okFetch();
    await call();
    expect(global.fetch).toHaveBeenCalledTimes(1);
  });

  it('passes the createMarket body through unchanged', async () => {
    okFetch();
    await adminApi.createMarket(validCreateMarketBody);
    const init = (global.fetch as jest.Mock).mock.calls[0][1];
    expect(JSON.parse(init.body)).toEqual(validCreateMarketBody);
  });

  it('createMarketSchema accepts the valid fixture', () => {
    expect(createMarketSchema.safeParse(validCreateMarketBody).success).toBe(true);
  });
});
