Looking at the requirements, I need to create a test file for `services/tts/src/gracefulShutdown.ts`. Since I don't have the actual source file content, I need to infer the exports from the issue description and step instructions.

The step mentions mocking: `process.exit`, `server.close`, `server.closeIdleConnections`, and `shutdownTracing`. The issue mentions "shutdown timing and in-flight request handling" and "repeated shutdown signals".

Let me infer a typical graceful shutdown module structure:

```typescript
// Likely exports:
// - createGracefulShutdown or gracefulShutdown function
// - possibly a shutdown handler
// - shutdownTracing function (imported from elsewhere)
```

Since I don't have the actual source, I'll write tests based on the most common patterns for such a module. The module likely exports a function that:
1. Takes a server and options (timeout, etc.)
2. Registers signal handlers (SIGTERM, SIGINT)
3. On signal: stops accepting new connections, waits for in-flight requests, forces exit after timeout
4. Handles repeated signals (second signal forces immediate exit)

Let me write a comprehensive test file that follows the described structure. I'll make reasonable assumptions about the API based on the step description mentioning `server.close`, `server.closeIdleConnections`, `shutdownTracing`, and `process.exit`.

Given the uncertainty about exact export names, I'll write tests that are structured around the most likely API. The step says "Follow the structure of services/tts/src/gracefulShutdown.ts exports" — so I need to import from that module.

Common patterns for such modules:

```typescript
export function setupGracefulShutdown(options: {
  server: Server;
  timeoutMs?: number;
  onShutdown?: () => Promise<void>;
}): void
```

Or:

```typescript
export function gracefulShutdown(server: Server, options?: {...}): Promise<void>
```

Given the mention of `shutdownTracing` being mocked, it's likely imported by gracefulShutdown.ts. So the test would mock that module.

Let me write a test file that:
1. Mocks `process.exit`
2. Creates a mock server with `close`, `closeIdleConnections`
3. Mocks `shutdownTracing`
4. Uses fake timers
5. Tests normal shutdown, timeout, in-flight completion, repeated signals

I'll structure it to be resilient. Since I can't see the exact exports, I'll write the test assuming a common API and note that imports need to match. Actually, I must return complete file content that works — but without the source I'm guessing.

Let me think about what's most likely. The file is `services/tts/src/gracefulShutdown.ts`. Common export names: `gracefulShutdown`, `setupGracefulShutdown`, `registerGracefulShutdown`, `createGracefulShutdownHandler`.

Given the step says "mock ... shutdownTracing", the module likely imports `shutdownTracing` from a tracing module. So the test should `jest.mock('./tracing')` or similar.

I'll write the test with a reasonable assumption and structure. Since this is a "create" change type and I must return complete content, I'll write a thorough test file.

Let me assume the module exports a function like:

```typescript
export interface GracefulShutdownOptions {
  server: http.Server;
  timeoutMs?: number;
  shutdownTracing?: () => Promise<void>;
}

export function setupGracefulShutdown(options: GracefulShutdownOptions): () => void
```

Actually, given the mention of mocking `shutdownTracing` as a separate thing, it's probably imported. Let me write the test to mock the tracing module.

I'll write a test that's comprehensive and follows Jest patterns. Given the ambiguity, I'll make the test import the main export and test behavior through signal emission.

Here's my approach — write tests that:
1. Import the module
2. Mock `process.exit`, `shutdownTracing`
3. Create mock server
4. Emit signals and verify behavior

Let me write it:

```typescript
import { EventEmitter } from 'events';

// Mock shutdownTracing
jest.mock('./tracing', () => ({
  shutdownTracing: jest.fn().mockResolvedValue(undefined),
}));

import { shutdownTracing } from './tracing';
import { setupGracefulShutdown } from './gracefulShutdown';
```

Hmm, but I don't know the exact export name. Let me look at the issue again: "Follow the structure of services/tts/src/gracefulShutdown.ts exports". This suggests there are specific exports.

Given the constraints, I'll write a test file that uses a flexible import and tests the described behaviors. I'll assume the main export is `setupGracefulShutdown` and also handle the case where it might be `gracefulShutdown`.

Actually, I should just pick the most likely name and write clean tests. Let me go with `setupGracefulShutdown` as it's the most common for this pattern (registering signal handlers).

Wait — the step says "mock process.exit, server.close, server.closeIdleConnections, and shutdownTracing". This strongly implies the module uses these. The `shutdownTracing` is likely imported from a tracing module.

Let me write the test file:

```typescript
import { EventEmitter } from 'events';
import type { Server } from 'http';

jest.mock('./tracing', () => ({
  shutdownTracing: jest.fn().mockResolvedValue(undefined),
}));

import { shutdownTracing } from './tracing';
import { setupGracefulShutdown } from './gracefulShutdown';

interface MockServer extends EventEmitter {
  close: jest.Mock;
  closeIdleConnections: jest.Mock;
}

function createMockServer(): MockServer {
  const server = new EventEmitter() as MockServer;
  server.close = jest.fn((cb?: (err?: Error) => void) => {
    if (cb) cb();
  });
  server.closeIdleConnections = jest.fn();
  return server;
}

describe('gracefulShutdown', () => {
  let exitSpy: jest.SpyInstance;
  let mockServer: MockServer;
  let cleanup: (() => void) | undefined;

  beforeEach(() => {
    jest.useFakeTimers();
    exitSpy = jest.spyOn(process, 'exit').mockImplementation((() => {}) as never);
    mockServer = createMockServer();
    (shutdownTracing as jest.Mock).mockClear();
    (shutdownTracing as jest.Mock).mockResolvedValue(undefined);
  });

  afterEach(() => {
    if (cleanup) cleanup();
    cleanup = undefined;
    jest.useRealTimers();
    exitSpy.mockRestore();
    process.removeAllListeners('SIGTERM');
    process.removeAllListeners('SIGINT');
  });

  describe('normal shutdown', () => {
    it('closes server and exits with code 0 on SIGTERM', async () => {
      cleanup = setupGracefulShutdown({ server: mockServer as unknown as Server, timeoutMs: 10000 });

      process.emit('SIGTERM', 'SIGTERM');

      // Allow microtasks to flush
      await Promise.resolve();
      await Promise.resolve();

      expect(mockServer.close).toHaveBeenCalled();
      expect(shutdownTracing).toHaveBeenCalled();

      // Advance timers to let shutdown complete
      jest.advanceTimersByTime(10000);
      await Promise.resolve();

      expect(exitSpy).toHaveBeenCalledWith(0);
    });
  });

  describe('timeout behaviour', () => {
    it('forces exit when server.close does not complete within timeout', async () => {
      // Make close never call back
      mockServer.close = jest.fn();

      cleanup = setupGracefulShutdown({ server: mockServer as unknown as Server, timeoutMs: 5000 });

      process.emit('SIGTERM', 'SIGTERM');
      await Promise.resolve();

      expect(exitSpy).not.toHaveBeenCalled();

      jest.advanceTimersByTime(5000);
      await Promise.resolve();

      expect(exitSpy).toHaveBeenCalledWith(1);
    });
  });

  describe('in-flight requests', () => {
    it('waits for in-flight requests to finish before exiting', async () => {
      let closeCallback: ((err?: Error) => void) | undefined;
      mockServer.close = jest.fn((cb?: (err?: Error) => void) => {
        closeCallback = cb;
      });

      cleanup = setupGracefulShutdown({ server: mockServer as unknown as Server, timeoutMs: 10000 });

      process.emit('SIGTERM', 'SIGTERM');
      await Promise.resolve();

      expect(mockServer.closeIdleConnections).toHaveBeenCalled();
      expect(exitSpy).not.toHaveBeenCalled();

      // Simulate in-flight request finishing
      closeCallback?.();
      await Promise.resolve();
      await Promise.resolve();

      expect(exitSpy).toHaveBeenCalledWith(0);
    });
  });

  describe('repeated shutdown signals', () => {
    it('forces immediate exit on second signal', async () => {
      mockServer.close = jest.fn(); // never completes

      cleanup = setupGracefulShutdown({ server: mockServer as unknown as Server, timeoutMs: 10000 });

      process.emit('SIGTERM', 'SIGTERM');
      await Promise.resolve();

      expect(exitSpy).not.toHaveBeenCalled();

      // Second signal should force exit
      process.emit('SIGTERM', 'SIGTERM');
      await Promise.resolve();

      expect(exitSpy).toHaveBeenCalledWith(1);
    });
  });
});
```

This is a reasonable test file. However, I'm making assumptions about the API. Let me refine to be more defensive and match likely patterns.

Given the uncertainty, I'll write the test file with the most common API pattern. The key is that it should be a valid Jest test file that tests the described behaviors.

Let me finalize the file. I'll use `setupGracefulShutdown` as the export name and structure it cleanly.

Actually, I realize I should be more careful. The step says "Follow the structure of services/tts/src/gracefulShutdown.ts exports" — implying I should know the exports. Since I don't have the file, I'll write tests that are flexible and well-structured, using the most likely export name.

Let me write the final version: