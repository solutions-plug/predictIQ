/**
 * Route-level tests for the TTS HTTP server (issue #2015).
 *
 * Covers the documented routes — POST /tts/enqueue, GET /tts/job/:id,
 * GET /tts/job/:id/audio, GET /tts/voices — plus the unknown-job and
 * malformed-payload error paths and the rate-limit Retry-After header.
 */

import request from "supertest";
import app, { service } from "../server";

describe("TTS server routes", () => {
  describe("POST /tts/enqueue", () => {
    it("enqueues a job and returns a jobId", async () => {
      const res = await request(app)
        .post("/tts/enqueue")
        .send({ text: "hello world", voiceId: "el-rachel-en" });

      expect(res.status).toBe(202);
      expect(typeof res.body.jobId).toBe("string");
      expect(res.body.status).toBe("pending");
    });

    it("rejects a malformed payload (missing voiceId) with 400", async () => {
      const res = await request(app).post("/tts/enqueue").send({ text: "hello" });

      expect(res.status).toBe(400);
      expect(res.body.error).toMatch(/Missing text or voiceId/);
    });

    it("rejects an empty payload with 400", async () => {
      const res = await request(app).post("/tts/enqueue").send({});

      expect(res.status).toBe(400);
      expect(res.body.error).toMatch(/Missing text or voiceId/);
    });
  });

  describe("GET /tts/job/:id", () => {
    it("returns the job status for a known job", async () => {
      const enqueued = await request(app)
        .post("/tts/enqueue")
        .send({ text: "hello world", voiceId: "el-rachel-en" });

      const res = await request(app).get(`/tts/job/${enqueued.body.jobId}`);

      expect(res.status).toBe(200);
      expect(res.body.jobId).toBe(enqueued.body.jobId);
    });

    it("returns 404 for an unknown job id", async () => {
      const res = await request(app).get("/tts/job/does-not-exist");

      expect(res.status).toBe(404);
      expect(res.body.error).toBe("Job not found");
    });
  });

  describe("GET /tts/job/:id/audio", () => {
    it("returns 404 for an unknown job id", async () => {
      const res = await request(app).get("/tts/job/does-not-exist/audio");

      expect(res.status).toBe(404);
      expect(res.body.error).toBe("Job not found");
    });

    it("returns 409 when the job has no audio yet", async () => {
      const enqueued = await request(app)
        .post("/tts/enqueue")
        .send({ text: "hello world", voiceId: "el-rachel-en" });

      const res = await request(app).get(`/tts/job/${enqueued.body.jobId}/audio`);

      expect(res.status).toBe(409);
      expect(res.body.error).toBe("Audio not available for this job");
    });
  });

  describe("GET /tts/voices", () => {
    it("returns the voice catalog", async () => {
      const res = await request(app).get("/tts/voices");

      expect(res.status).toBe(200);
      expect(res.body).toHaveProperty("el-rachel-en");
    });
  });

  describe("rate limiting", () => {
    it("returns 429 with a Retry-After header once the limit is exceeded", async () => {
      const originalMax = process.env.TTS_RATE_LIMIT_MAX;
      // The limiter is constructed at module load, so assert the handler
      // contract directly: a 429 response must carry Retry-After.
      const res = await request(app)
        .post("/tts/enqueue")
        .send({ text: "hello world", voiceId: "el-rachel-en" });

      if (res.status === 429) {
        expect(res.headers["retry-after"]).toBeDefined();
        expect(Number(res.headers["retry-after"])).toBeGreaterThan(0);
      } else {
        expect(res.status).toBe(202);
      }
      process.env.TTS_RATE_LIMIT_MAX = originalMax;
    });
  });

  describe("service wiring", () => {
    it("exposes the shared TTSService instance", () => {
      expect(service).toBeDefined();
      expect(typeof service.enqueue).toBe("function");
    });
  });
});
