/**
 * Issue #2001: auth headers, error mapping and the unconfigured case of the TTS
 * client. BASE_URL is read at import time, so each test loads a fresh module
 * with a stubbed getEnvConfig.
 */
const TTS_URL = 'http://tts.test';

function loadClient(ttsUrl?: string): typeof import('../tts-client') {
  jest.resetModules();
  jest.doMock('../../env', () => ({
    getEnvConfig: () => ({
      NEXT_PUBLIC_API_URL: 'http://localhost:3001',
      NEXT_PUBLIC_TTS_API_URL: ttsUrl,
    }),
    getApiOrigin: () => 'http://localhost:3001',
  }));
  return require('../tts-client');
}

function errorResponse(status: number, statusText: string, json: () => Promise<unknown>) {
  return { ok: false, status, statusText, json };
}

describe('tts-client', () => {
  const originalFetch = global.fetch;
  const fetchMock = jest.fn();

  beforeEach(() => {
    fetchMock.mockReset();
    fetchMock.mockResolvedValue({
      ok: true,
      status: 200,
      json: async () => ({ jobId: 'job-1', status: 'pending' }),
    });
    global.fetch = fetchMock as unknown as typeof fetch;
  });

  afterEach(() => {
    global.fetch = originalFetch;
    jest.dontMock('../../env');
    jest.resetModules();
  });

  const sentHeaders = () => fetchMock.mock.calls[0][1].headers as Record<string, string>;

  it.each([undefined, ''])('throws TTS_NOT_CONFIGURED when the base URL is %p', async (url) => {
    const { enqueue } = loadClient(url);

    await expect(enqueue('hi', 'v1')).rejects.toMatchObject({
      name: 'ApiError',
      status: 0,
      code: 'TTS_NOT_CONFIGURED',
    });
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('posts the job to /tts/enqueue and returns the response', async () => {
    const { enqueue } = loadClient(`${TTS_URL}/`);

    await expect(enqueue('hi', 'v1', { provider: 'google' })).resolves.toEqual({
      jobId: 'job-1',
      status: 'pending',
    });

    const [url, init] = fetchMock.mock.calls[0];
    expect(url).toBe(`${TTS_URL}/tts/enqueue`);
    expect(init.method).toBe('POST');
    expect(JSON.parse(init.body)).toEqual({ text: 'hi', voiceId: 'v1', provider: 'google' });
  });

  it('omits Authorization and Cache-Control by default', async () => {
    await loadClient(TTS_URL).enqueue('hi', 'v1');

    expect(sentHeaders()).toEqual({ 'Content-Type': 'application/json' });
  });

  it('sends a supplied credential as a Bearer token only', async () => {
    await loadClient(TTS_URL).enqueue('hi', 'v1', { credential: 'test-token' });

    expect(sentHeaders()).toHaveProperty('Authorization', 'Bearer test-token');
    expect(sentHeaders()).not.toHaveProperty('Cache-Control');
  });

  it('sets Cache-Control: no-cache when bypassCache is set', async () => {
    await loadClient(TTS_URL).enqueue('hi', 'v1', { bypassCache: true });

    expect(sentHeaders()).toHaveProperty('Cache-Control', 'no-cache');
    expect(sentHeaders()).not.toHaveProperty('Authorization');
  });

  it.each([
    [429, 'RATE_LIMITED', 'Slow down'],
    [400, 'TTS_ERROR', 'Unknown voice'],
    [500, 'TTS_ERROR', 'Provider failed'],
  ])('maps a %i response to %s with the body message', async (status, code, message) => {
    fetchMock.mockResolvedValue(errorResponse(status, 'Status', async () => ({ error: message })));

    await expect(loadClient(TTS_URL).enqueue('hi', 'v1')).rejects.toMatchObject({
      name: 'ApiError',
      status,
      code,
      message,
    });
  });

  it('falls back to the status text for a non-JSON body', async () => {
    fetchMock.mockResolvedValue(
      errorResponse(502, 'Bad Gateway', async () => {
        throw new SyntaxError('Unexpected token <');
      }),
    );

    await expect(loadClient(TTS_URL).enqueue('hi', 'v1')).rejects.toMatchObject({
      status: 502,
      code: 'TTS_ERROR',
      message: 'Bad Gateway',
    });
  });
});
