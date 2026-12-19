/**
 * Test for issue #1132: rate limiter bypass via a rotating Authorization header.
 *
 * The bucket key must be derived from the caller's IP address only — never
 * from the (unvalidated, optional) Authorization header — otherwise a caller
 * can rotate a fake credential on every request to get a fresh rate-limit
 * bucket each time.
 */

import { Request } from "express";
import rateLimit from "express-rate-limit";
import { rateLimitKeyGenerator } from "../rateLimitKey";

function mockRequest(ip: string, authHeader?: string): Request {
  return {
    ip,
    headers: authHeader ? { authorization: authHeader } : {},
  } as unknown as Request;
}

describe("rateLimitKeyGenerator", () => {
  it("keys on IP regardless of Authorization header presence", () => {
    const withAuth = mockRequest("1.2.3.4", "Bearer fake-token");
    const withoutAuth = mockRequest("1.2.3.4");
    expect(rateLimitKeyGenerator(withAuth)).toBe(rateLimitKeyGenerator(withoutAuth));
  });

  it("returns the same key across a rotating fake Authorization header", () => {
    const keys = new Set<string>();
    for (let i = 0; i < 20; i++) {
      keys.add(rateLimitKeyGenerator(mockRequest("9.8.7.6", `Bearer fake-token-${i}`)));
    }
    // Every request should collapse to the same bucket key.
    expect(keys.size).toBe(1);
    expect([...keys][0]).toBe("ip:9.8.7.6");
  });

  it("isolates buckets by IP", () => {
    expect(rateLimitKeyGenerator(mockRequest("1.1.1.1"))).not.toBe(
      rateLimitKeyGenerator(mockRequest("2.2.2.2"))
    );
  });
});

describe("rateLimitKeyGenerator — identity derivation contract (#1940)", () => {
  it("key is stable: the same client IP always derives the same key", () => {
    const a = rateLimitKeyGenerator(mockRequest("10.0.0.1"));
    const b = rateLimitKeyGenerator(mockRequest("10.0.0.1"));
    expect(a).toBe(b);
    expect(a).toBe("ip:10.0.0.1");
  });

  it("missing identifier falls back to the documented default key 'ip:unknown'", () => {
    const req = { headers: {} } as unknown as Request;
    expect(rateLimitKeyGenerator(req)).toBe("ip:unknown");
  });

  it("spoofed X-Forwarded-For / X-Real-IP / X-Client-Id headers neither split nor share the key (only req.ip counts)", () => {
    const base = mockRequest("7.7.7.7");
    const spoofed = {
      ip: "7.7.7.7",
      headers: {
        "x-forwarded-for": "6.6.6.6",
        "x-real-ip": "5.5.5.5",
        "x-client-id": "attacker-1",
      },
    } as unknown as Request;
    expect(rateLimitKeyGenerator(spoofed)).toBe(rateLimitKeyGenerator(base));

    const otherClientSameHeaders = {
      ip: "8.8.8.8",
      headers: { "x-forwarded-for": "7.7.7.7" },
    } as unknown as Request;
    expect(rateLimitKeyGenerator(otherClientSameHeaders)).not.toBe(rateLimitKeyGenerator(base));
  });
});

describe("rateLimitKeyGenerator — table-driven derivation (#2009)", () => {
  type Case = {
    name: string;
    req: unknown;
    expected: string;
  };

  const cases: Case[] = [
    // IPv4 client addresses
    { name: "IPv4 loopback", req: { ip: "127.0.0.1", headers: {} }, expected: "ip:127.0.0.1" },
    { name: "IPv4 public", req: { ip: "203.0.113.9", headers: {} }, expected: "ip:203.0.113.9" },
    // IPv6 client addresses
    { name: "IPv6 loopback", req: { ip: "::1", headers: {} }, expected: "ip:::1" },
    {
      name: "IPv6 full form",
      req: { ip: "2001:db8:85a3:0:0:8a2e:370:7334", headers: {} },
      expected: "ip:2001:db8:85a3:0:0:8a2e:370:7334",
    },
    {
      name: "IPv6 compressed form",
      req: { ip: "2001:db8::1", headers: {} },
      expected: "ip:2001:db8::1",
    },
    {
      name: "IPv4-mapped IPv6",
      req: { ip: "::ffff:192.0.2.128", headers: {} },
      expected: "ip:::ffff:192.0.2.128",
    },
    // Missing / malformed identifiers
    { name: "missing ip", req: { headers: {} }, expected: "ip:unknown" },
    { name: "undefined ip", req: { ip: undefined, headers: {} }, expected: "ip:unknown" },
    { name: "null ip", req: { ip: null, headers: {} }, expected: "ip:unknown" },
    { name: "empty ip", req: { ip: "", headers: {} }, expected: "ip:" },
    {
      name: "malformed ip string is passed through verbatim",
      req: { ip: "not-an-ip", headers: {} },
      expected: "ip:not-an-ip",
    },
    {
      name: "malformed forwarded header is ignored (only req.ip counts)",
      req: { ip: "198.51.100.4", headers: { "x-forwarded-for": "garbage, , ," } },
      expected: "ip:198.51.100.4",
    },
    {
      name: "malformed forwarded header with missing req.ip falls back to unknown",
      req: { headers: { "x-forwarded-for": "garbage, , ," } },
      expected: "ip:unknown",
    },
    // Trust-proxy enabled: Express has already resolved req.ip from XFF
    {
      name: "trust proxy enabled: req.ip resolved from X-Forwarded-For",
      req: { ip: "203.0.113.7", headers: { "x-forwarded-for": "203.0.113.7" } },
      expected: "ip:203.0.113.7",
    },
    {
      name: "trust proxy enabled: multi-hop XFF resolved to client",
      req: {
        ip: "198.51.100.1",
        headers: { "x-forwarded-for": "198.51.100.1, 10.0.0.1, 10.0.0.2" },
      },
      expected: "ip:198.51.100.1",
    },
    {
      name: "trust proxy enabled: IPv6 client resolved from X-Forwarded-For",
      req: { ip: "2001:db8::42", headers: { "x-forwarded-for": "2001:db8::42" } },
      expected: "ip:2001:db8::42",
    },
    // Trust-proxy disabled: req.ip is the socket peer, XFF must not be used
    {
      name: "trust proxy disabled: X-Forwarded-For ignored, socket peer used",
      req: { ip: "10.0.0.5", headers: { "x-forwarded-for": "203.0.113.7" } },
      expected: "ip:10.0.0.5",
    },
    {
      name: "trust proxy disabled: X-Real-IP ignored, socket peer used",
      req: { ip: "10.0.0.6", headers: { "x-real-ip": "203.0.113.8" } },
      expected: "ip:10.0.0.6",
    },
  ];

  it.each(cases)("$name", ({ req, expected }) => {
    expect(rateLimitKeyGenerator(req as Request)).toBe(expected);
  });

  it("derives distinct keys for distinct IPv4 and IPv6 clients", () => {
    const keys = new Set(
      ["1.1.1.1", "2.2.2.2", "::1", "2001:db8::1", "::ffff:192.0.2.128"].map((ip) =>
        rateLimitKeyGenerator(mockRequest(ip))
      )
    );
    expect(keys.size).toBe(5);
  });
});

describe("Express rate limiter — rotating Authorization header", () => {
  it("still enforces the limit when the caller rotates a fake Authorization header per request", async () => {
    const limiter = rateLimit({
      windowMs: 60_000,
      max: 3,
      keyGenerator: rateLimitKeyGenerator,
      standardHeaders: false,
      legacyHeaders: false,
    });

    const ip = "5.5.5.5";
    let blocked = 0;
    let allowed = 0;

    for (let i = 0; i < 6; i++) {
      const req = mockRequest(ip, `Bearer rotating-fake-${i}`);
      const res: any = {
        setHeader: jest.fn(),
        getHeader: jest.fn(),
        removeHeader: jest.fn(),
        status: jest.fn().mockReturnThis(),
        json: jest.fn(),
        send: jest.fn(),
        end: jest.fn(),
        headersSent: false,
      };
      let nextCalled = false;
      await new Promise<void>((resolve) => {
        limiter(req, res, () => {
          nextCalled = true;
          resolve();
        });
        // express-rate-limit's handler path doesn't call next(); resolve for that case too.
        if (res.status.mock.calls.length > 0) resolve();
      });
      if (nextCalled) allowed++;
      else blocked++;
    }

    expect(allowed).toBe(3);
    expect(blocked).toBe(3);
  });
});
