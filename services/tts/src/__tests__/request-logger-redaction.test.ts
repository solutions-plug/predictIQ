import { EventEmitter } from "events";
import { redactPath, requestLogger } from "../requestLogger";

/**
 * The request logger is allowlist-based: it only ever logs requestId,
 * traceId, method, path (job ids redacted), status and durationMs. These
 * tests pin that down so a future change can't start logging headers,
 * query strings or bodies that carry credentials.
 */

const SECRETS = [
  "Bearer SECRET-BEARER",
  "SECRET-API-KEY",
  "SECRET-QUERY-TOKEN",
  "SECRET-BODY-TOKEN",
  "SECRET-NESTED-PASSWORD",
  "SECRET-COOKIE",
  "SECRET-PROXY",
];

function run(req: any, statusCode = 200): Record<string, unknown> {
  const lines: string[] = [];
  const spy = jest.spyOn(console, "log").mockImplementation((l: string) => {
    lines.push(l);
  });
  const res: any = new EventEmitter();
  res.statusCode = statusCode;
  res.setHeader = jest.fn();
  const next = jest.fn();
  requestLogger(req, res, next);
  res.emit("finish");
  spy.mockRestore();
  expect(next).toHaveBeenCalledTimes(1);
  expect(lines).toHaveLength(1);
  return { raw: lines[0], ...JSON.parse(lines[0]) };
}

describe("requestLogger redaction", () => {
  afterEach(() => jest.restoreAllMocks());

  it("never logs authorization, api-key, cookie or proxy headers in any casing", () => {
    const rec = run({
      method: "POST",
      path: "/tts/synthesize",
      headers: {
        Authorization: "Bearer SECRET-BEARER",
        "X-API-KEY": "SECRET-API-KEY",
        Cookie: "sid=SECRET-COOKIE",
        "proxy-authorization": "Basic SECRET-PROXY",
      },
    });
    for (const secret of SECRETS) expect(rec.raw).not.toContain(secret);
    expect(String(rec.raw).toLowerCase()).not.toMatch(/authorization|api-key|cookie/);
  });

  it("never logs query-string or nested body tokens", () => {
    const rec = run({
      method: "POST",
      path: "/tts/synthesize",
      originalUrl: "/tts/synthesize?token=SECRET-QUERY-TOKEN",
      url: "/tts/synthesize?token=SECRET-QUERY-TOKEN",
      query: { token: "SECRET-QUERY-TOKEN" },
      body: { token: "SECRET-BODY-TOKEN", auth: { Password: "SECRET-NESTED-PASSWORD" } },
      headers: {},
    });
    for (const secret of SECRETS) expect(rec.raw).not.toContain(secret);
    expect(rec.path).toBe("/tts/synthesize");
  });

  it("logs only the allowlisted fields", () => {
    const rec = run({
      method: "GET",
      path: "/health",
      headers: { traceparent: "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01" },
    });
    const { raw: _raw, ...fields } = rec;
    expect(Object.keys(fields).sort()).toEqual(
      ["durationMs", "level", "method", "msg", "path", "requestId", "status", "time", "traceId"].sort(),
    );
  });

  it("preserves non-sensitive fields", () => {
    const rec = run(
      {
        method: "DELETE",
        path: "/tts/job/job-123",
        headers: {
          "x-request-id": "req-abc.123",
          traceparent: "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01",
        },
      },
      404,
    );
    expect(rec.method).toBe("DELETE");
    expect(rec.status).toBe(404);
    expect(rec.requestId).toBe("req-abc.123");
    expect(rec.traceId).toBe("0af7651916cd43dd8448eb211c80319c");
    expect(rec.path).toBe("/tts/job/:id");
    expect(typeof rec.durationMs).toBe("number");
  });

  it("replaces a malformed x-request-id instead of echoing it", () => {
    const rec = run({
      method: "GET",
      path: "/health",
      headers: { "x-request-id": "Bearer SECRET-BEARER\nforged-line" },
    });
    expect(rec.raw).not.toContain("SECRET-BEARER");
    expect(rec.requestId).toMatch(/^[0-9a-f-]{36}$/);
  });
});

describe("redactPath", () => {
  it("redacts the job id segment", () => {
    expect(redactPath("/tts/job/abc-123")).toBe("/tts/job/:id");
    expect(redactPath("/tts/job/abc-123/audio")).toBe("/tts/job/:id/audio");
  });

  it("leaves other paths unchanged", () => {
    expect(redactPath("/tts/synthesize")).toBe("/tts/synthesize");
    expect(redactPath("/health")).toBe("/health");
    expect(redactPath("/other/tts/job/abc")).toBe("/other/tts/job/abc");
  });
});
