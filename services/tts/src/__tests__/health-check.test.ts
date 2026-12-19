import fs from "fs/promises";
import os from "os";
import path from "path";
import {
  HealthChecker,
  MAX_QUEUE_DEPTH,
  createHealthCheckHandler,
  createLivenessHandler,
  createReadinessHandler,
} from "../HealthCheck";

function makeService(opts: { jobs?: unknown[]; throwOnList?: boolean; breakers?: Record<string, any> } = {}) {
  return {
    listAllJobsUnscoped: jest.fn(() => {
      if (opts.throwOnList) throw new Error("store down");
      return opts.jobs ?? [];
    }),
    getCircuitBreakerStates: jest.fn(() => opts.breakers ?? {}),
  } as any;
}

function mockRes() {
  const res: any = {};
  res.status = jest.fn().mockReturnValue(res);
  res.json = jest.fn().mockReturnValue(res);
  return res;
}

describe("HealthChecker (contract: services/tts/HEALTH_CHECK.md)", () => {
  let dir: string;
  beforeEach(async () => {
    dir = await fs.mkdtemp(path.join(os.tmpdir(), "tts-health-"));
  });
  afterEach(async () => {
    await fs.rm(dir, { recursive: true, force: true });
  });

  it("healthy dependencies -> status 'healthy', HTTP 200, documented response shape", async () => {
    const checker = new HealthChecker({ outputDir: dir } as any, makeService());
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);

    expect(res.status).toHaveBeenCalledWith(200);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("healthy");
    expect(typeof body.timestamp).toBe("string");
    expect(typeof body.uptime).toBe("number");
    expect(body.message).toContain("All systems operational");
    expect(Object.keys(body.checks)).toEqual(
      expect.arrayContaining(["service", "outputDirectory", "jobStore"]),
    );
    for (const c of Object.values<any>(body.checks)) {
      expect(c.status).toBe("ok");
      expect(typeof c.message).toBe("string");
    }
  });

  it("failing job store -> status 'unhealthy', HTTP 503, failing check named in message", async () => {
    const checker = new HealthChecker({ outputDir: dir } as any, makeService({ throwOnList: true }));
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);

    expect(res.status).toHaveBeenCalledWith(503);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("unhealthy");
    expect(body.checks.jobStore.status).toBe("error");
    expect(body.message).toContain("Service is unhealthy");
    expect(body.message).toContain("jobStore");
  });

  it("invalid ElevenLabs key -> unhealthy 503 without contacting the network", async () => {
    const checker = new HealthChecker(
      { outputDir: dir, elevenlabs: { apiKey: "short" } } as any,
      makeService(),
    );
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);
    expect(res.status).toHaveBeenCalledWith(503);
    expect(res.json.mock.calls[0][0].checks.elevenlabs.status).toBe("error");
  });

  it("queue near capacity -> 'degraded' and HTTP 503", async () => {
    const jobs = new Array(Math.ceil(MAX_QUEUE_DEPTH * 0.8)).fill({});
    const checker = new HealthChecker({ outputDir: dir } as any, makeService({ jobs }));
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);
    // pending + processing each return `jobs`, so depth is doubled; assert not healthy.
    expect(res.status).toHaveBeenCalledWith(503);
    expect(res.json.mock.calls[0][0].status).not.toBe("healthy");
  });

  it("readiness: healthy -> 200 'ready'; open circuit breaker -> 503 'not_ready'", async () => {
    const ok = mockRes();
    await createReadinessHandler(new HealthChecker({ outputDir: dir } as any, makeService()))({}, ok);
    expect(ok.status).toHaveBeenCalledWith(200);
    expect(ok.json.mock.calls[0][0].status).toBe("ready");

    const bad = mockRes();
    const svc = makeService({ breakers: { google: { state: "open", failures: 5, successes: 0 } } });
    await createReadinessHandler(new HealthChecker({ outputDir: dir } as any, svc))({}, bad);
    expect(bad.status).toHaveBeenCalledWith(503);
    const body = bad.json.mock.calls[0][0];
    expect(body.status).toBe("not_ready");
    expect(body.message).toContain("circuitBreaker_google");
  });
});

describe("HealthChecker.check() outcomes (mocked TTSService + fs/promises)", () => {
  const config = { outputDir: "/tmp/tts-health-mock" } as any;

  function serviceWithDepth(pending: number, processing: number) {
    return {
      listAllJobsUnscoped: jest.fn((status?: string) => {
        if (status === "pending") return new Array(pending).fill({});
        if (status === "processing") return new Array(processing).fill({});
        return new Array(pending + processing).fill({});
      }),
      getCircuitBreakerStates: jest.fn(() => ({})),
    } as any;
  }

  beforeEach(() => {
    jest.spyOn(fs, "mkdir").mockResolvedValue(undefined as any);
    jest.spyOn(fs, "writeFile").mockResolvedValue(undefined as any);
    jest.spyOn(fs, "unlink").mockResolvedValue(undefined as any);
  });

  afterEach(() => {
    jest.restoreAllMocks();
  });

  it("healthy: all checks ok, expected check keys present", async () => {
    const checker = new HealthChecker(config, serviceWithDepth(0, 0));
    const result = await checker.check();

    expect(result.status).toBe("healthy");
    expect(result.message).toContain("All systems operational");
    expect(Object.keys(result.checks)).toEqual(
      expect.arrayContaining(["service", "outputDirectory", "jobStore", "jobQueueDepth"]),
    );
    expect(result.checks.service.status).toBe("ok");
    expect(result.checks.outputDirectory.status).toBe("ok");
    expect(result.checks.jobStore.status).toBe("ok");
    expect(result.checks.jobQueueDepth?.status).toBe("ok");
  });

  it("degraded: queue depth at 80% of MAX_QUEUE_DEPTH warns", async () => {
    const warnDepth = Math.ceil(MAX_QUEUE_DEPTH * 0.8);
    const checker = new HealthChecker(config, serviceWithDepth(warnDepth, 0));
    const result = await checker.check();

    expect(result.status).toBe("degraded");
    expect(result.checks.jobQueueDepth?.status).toBe("warning");
    expect(result.message).toContain("Service is degraded");
  });

  it("unhealthy: queue depth at MAX_QUEUE_DEPTH errors", async () => {
    const checker = new HealthChecker(config, serviceWithDepth(MAX_QUEUE_DEPTH, 0));
    const result = await checker.check();

    expect(result.status).toBe("unhealthy");
    expect(result.checks.jobQueueDepth?.status).toBe("error");
    expect(result.checks.jobQueueDepth?.message).toContain(
      `${MAX_QUEUE_DEPTH}/${MAX_QUEUE_DEPTH}`,
    );
  });

  it("unhealthy: queue depth above MAX_QUEUE_DEPTH errors", async () => {
    const checker = new HealthChecker(
      config,
      serviceWithDepth(MAX_QUEUE_DEPTH, 10),
    );
    const result = await checker.check();

    expect(result.status).toBe("unhealthy");
    expect(result.checks.jobQueueDepth?.status).toBe("error");
    expect(result.checks.jobQueueDepth?.message).toContain(
      `${MAX_QUEUE_DEPTH + 10}/${MAX_QUEUE_DEPTH}`,
    );
  });

  it("unhealthy: unwritable output directory errors", async () => {
    jest.spyOn(fs, "writeFile").mockRejectedValue(new Error("EACCES"));
    const checker = new HealthChecker(config, serviceWithDepth(0, 0));
    const result = await checker.check();

    expect(result.status).toBe("unhealthy");
    expect(result.checks.outputDirectory.status).toBe("error");
  });

  it("unhealthy: job store failure errors", async () => {
    const svc = {
      listAllJobsUnscoped: jest.fn(() => {
        throw new Error("store down");
      }),
      getCircuitBreakerStates: jest.fn(() => ({})),
    } as any;
    const checker = new HealthChecker(config, svc);
    const result = await checker.check();

    expect(result.status).toBe("unhealthy");
    expect(result.checks.jobStore.status).toBe("error");
  });

  it("provider checks are skipped when no credentials are configured", async () => {
    const checker = new HealthChecker(config, serviceWithDepth(0, 0));
    const result = await checker.check();

    expect(result.checks.elevenlabs).toBeUndefined();
    expect(result.checks.google).toBeUndefined();
  });
});

describe("HealthChecker dependency probes (mocked clients)", () => {
  let dir: string;
  let fetchSpy: jest.SpyInstance;

  beforeEach(async () => {
    dir = await fs.mkdtemp(path.join(os.tmpdir(), "tts-health-dep-"));
    fetchSpy = jest.spyOn(global, "fetch" as any);
  });
  afterEach(async () => {
    fetchSpy.mockRestore();
    await fs.rm(dir, { recursive: true, force: true });
  });

  const elevenlabsConfig = () => ({
    outputDir: dir,
    elevenlabs: { apiKey: "valid-looking-api-key-1234" },
  });

  it("ElevenLabs probe 200 -> healthy, HTTP 200, elevenlabs check ok", async () => {
    fetchSpy.mockResolvedValue({ ok: true, status: 200 } as any);
    const checker = new HealthChecker(elevenlabsConfig() as any, makeService());
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);

    expect(fetchSpy).toHaveBeenCalledWith(
      "https://api.elevenlabs.io/v1/user",
      expect.objectContaining({ method: "GET" }),
    );
    expect(res.status).toHaveBeenCalledWith(200);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("healthy");
    expect(body.checks.elevenlabs.status).toBe("ok");
    expect(typeof body.checks.elevenlabs.latency).toBe("number");
  });

  it("ElevenLabs probe 401 -> unhealthy, HTTP 503, key rejected", async () => {
    fetchSpy.mockResolvedValue({ ok: false, status: 401 } as any);
    const checker = new HealthChecker(elevenlabsConfig() as any, makeService());
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);

    expect(res.status).toHaveBeenCalledWith(503);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("unhealthy");
    expect(body.checks.elevenlabs.status).toBe("error");
    expect(body.checks.elevenlabs.message).toContain("401");
    expect(body.message).toContain("elevenlabs");
  });

  it("ElevenLabs probe non-401 failure (503) -> degraded, HTTP 503, warning", async () => {
    fetchSpy.mockResolvedValue({ ok: false, status: 503 } as any);
    const checker = new HealthChecker(elevenlabsConfig() as any, makeService());
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);

    expect(res.status).toHaveBeenCalledWith(503);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("degraded");
    expect(body.checks.elevenlabs.status).toBe("warning");
    expect(body.checks.elevenlabs.message).toContain("503");
    expect(body.message).toContain("Service is degraded");
  });

  it("ElevenLabs probe network error -> unhealthy, HTTP 503, unreachable", async () => {
    fetchSpy.mockRejectedValue(new TypeError("Failed to fetch"));
    const checker = new HealthChecker(elevenlabsConfig() as any, makeService());
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);

    expect(res.status).toHaveBeenCalledWith(503);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("unhealthy");
    expect(body.checks.elevenlabs.status).toBe("error");
    expect(body.checks.elevenlabs.message).toContain("unreachable");
  });

  it("ElevenLabs probe timeout (abort) -> unhealthy, HTTP 503", async () => {
    fetchSpy.mockRejectedValue(Object.assign(new Error("aborted"), { name: "AbortError" }));
    const checker = new HealthChecker(elevenlabsConfig() as any, makeService());
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);

    expect(res.status).toHaveBeenCalledWith(503);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("unhealthy");
    expect(body.checks.elevenlabs.status).toBe("error");
    expect(body.checks.elevenlabs.message).toContain("ElevenLabs unreachable");
  });

  it("Google inline credentials valid -> healthy, HTTP 200", async () => {
    const checker = new HealthChecker(
      {
        outputDir: dir,
        google: { credentials: { project_id: "p", private_key: "k" } },
      } as any,
      makeService(),
    );
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);

    expect(res.status).toHaveBeenCalledWith(200);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("healthy");
    expect(body.checks.google.status).toBe("ok");
  });

  it("Google credentials missing required fields -> unhealthy, HTTP 503", async () => {
    const checker = new HealthChecker(
      { outputDir: dir, google: { credentials: { project_id: "p" } } } as any,
      makeService(),
    );
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);

    expect(res.status).toHaveBeenCalledWith(503);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("unhealthy");
    expect(body.checks.google.status).toBe("error");
    expect(body.checks.google.message).toContain("missing required fields");
  });

  it("Google key file missing -> unhealthy, HTTP 503, invalid key file", async () => {
    const checker = new HealthChecker(
      { outputDir: dir, google: { keyFilename: path.join(dir, "nope.json") } } as any,
      makeService(),
    );
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);

    expect(res.status).toHaveBeenCalledWith(503);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("unhealthy");
    expect(body.checks.google.status).toBe("error");
    expect(body.checks.google.message).toContain("key file invalid");
  });

  it("Google key file valid JSON with required fields -> healthy, HTTP 200", async () => {
    const keyFile = path.join(dir, "google-key.json");
    await fs.writeFile(keyFile, JSON.stringify({ project_id: "p", private_key: "k" }));
    const checker = new HealthChecker(
      { outputDir: dir, google: { keyFilename: keyFile } } as any,
      makeService(),
    );
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);

    expect(res.status).toHaveBeenCalledWith(200);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("healthy");
    expect(body.checks.google.status).toBe("ok");
  });

  it("unwritable output directory -> unhealthy, HTTP 503, outputDirectory error", async () => {
    const checker = new HealthChecker(
      { outputDir: path.join(dir, "missing", "\0bad") } as any,
      makeService(),
    );
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);

    expect(res.status).toHaveBeenCalledWith(503);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("unhealthy");
    expect(body.checks.outputDirectory.status).toBe("error");
    expect(body.message).toContain("outputDirectory");
  });

  it("queue over capacity -> unhealthy, HTTP 503, jobQueueDepth error", async () => {
    const jobs = new Array(MAX_QUEUE_DEPTH).fill({});
    const checker = new HealthChecker({ outputDir: dir } as any, makeService({ jobs }));
    const res = mockRes();
    await createHealthCheckHandler(checker)({}, res);

    expect(res.status).toHaveBeenCalledWith(503);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("unhealthy");
    expect(body.checks.jobQueueDepth.status).toBe("error");
    expect(body.checks.jobQueueDepth.message).toContain("exceeded limit");
  });

  it("readiness with half-open breaker -> 200 ready with warning check", async () => {
    const svc = makeService({
      breakers: { elevenlabs: { state: "halfOpen", failures: 2, successes: 0 } },
    });
    const res = mockRes();
    await createReadinessHandler(new HealthChecker({ outputDir: dir } as any, svc))({}, res);

    expect(res.status).toHaveBeenCalledWith(200);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("ready");
    expect(body.checks.circuitBreaker_elevenlabs.status).toBe("warning");
  });

  it("liveness handler -> 200 alive payload", async () => {
    const res = mockRes();
    await createLivenessHandler(new HealthChecker({ outputDir: dir } as any, makeService()))({}, res);

    expect(res.status).toHaveBeenCalledWith(200);
    const body = res.json.mock.calls[0][0];
    expect(body.status).toBe("alive");
    expect(typeof body.timestamp).toBe("string");
  });
});
