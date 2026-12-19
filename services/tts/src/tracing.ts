/**
 * OpenTelemetry tracing initialization for TTS service
 */

import { NodeSDK } from "@opentelemetry/sdk-node";
import { OTLPTraceExporter } from "@opentelemetry/exporter-trace-otlp-grpc";
import { resourceFromAttributes } from "@opentelemetry/resources";
import { SemanticResourceAttributes } from "@opentelemetry/semantic-conventions";
import { HttpInstrumentation } from "@opentelemetry/instrumentation-http";

let activeSdk: NodeSDK | undefined;

/** Flush and stop the OTEL SDK; never exits the process. */
export async function shutdownTracing(): Promise<void> {
  if (!activeSdk) return;
  try {
    await activeSdk.shutdown();
    console.log("Tracing terminated");
  } catch (error) {
    console.error("Error terminating tracing", error);
  }
}

/** Span attribute keys emitted by the TTS service (issue #2014). */
export const SPAN_ATTRIBUTES = {
  TTS_PROVIDER: "tts.provider",
  TTS_VOICE_ID: "tts.voice.id",
  TTS_TEXT_LENGTH: "tts.text.length",
  HEALTH_STATUS: "health.status",
} as const;

/** Build the span attributes for a TTS provider call. */
export function buildTtsSpanAttributes(
  provider: string,
  voiceId: string,
  textLength: number,
): Record<string, string | number> {
  return {
    [SPAN_ATTRIBUTES.TTS_PROVIDER]: provider,
    [SPAN_ATTRIBUTES.TTS_VOICE_ID]: voiceId,
    [SPAN_ATTRIBUTES.TTS_TEXT_LENGTH]: textLength,
  };
}

/** Build the span attributes for a health check span. */
export function buildHealthSpanAttributes(
  status: string,
): Record<string, string> {
  return {
    [SPAN_ATTRIBUTES.HEALTH_STATUS]: status,
  };
}

export function initTracing() {
  const otlpEndpoint = process.env.OTEL_EXPORTER_OTLP_ENDPOINT;
  if (!otlpEndpoint) {
    throw new Error(
      "OTEL_EXPORTER_OTLP_ENDPOINT is not set; cannot initialize tracing",
    );
  }
  const serviceName = process.env.OTEL_SERVICE_NAME || "predictiq-tts";
  const samplingRatio = parseFloat(process.env.OTEL_TRACE_SAMPLING_RATIO || "1.0");
  void samplingRatio;

  const traceExporter = new OTLPTraceExporter({
    url: otlpEndpoint,
  });

  const sdk = new NodeSDK({
    resource: resourceFromAttributes({
      [SemanticResourceAttributes.SERVICE_NAME]: serviceName,
      [SemanticResourceAttributes.SERVICE_VERSION]: "1.0.0",
    }),
    traceExporter,
    instrumentations: [
      new HttpInstrumentation({
        ignoreIncomingRequestHook: (req) => req.url === "/health",
      }),
    ],
  });

  sdk.start();

  // Shutdown is coordinated centrally by gracefulShutdown.ts (issue #1800).
  activeSdk = sdk;

  return sdk;
}
