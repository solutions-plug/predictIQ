import { afterEach, beforeEach, describe, expect, it, jest } from '@jest/globals';

const ENV_KEY = 'NEXT_PUBLIC_API_URL';

describe('next.config.js environment validation', () => {
  const originalEnvValue = process.env[ENV_KEY];

  beforeEach(() => {
    jest.resetModules();
  });

  afterEach(() => {
    if (originalEnvValue === undefined) {
      delete process.env[ENV_KEY];
    } else {
      process.env[ENV_KEY] = originalEnvValue;
    }
    jest.resetModules();
  });

  it('throws with a message naming NEXT_PUBLIC_API_URL when the variable is missing', () => {
    delete process.env[ENV_KEY];

    expect(() => {
      jest.isolateModules(() => {
        require('../../next.config');
      });
    }).toThrow(/NEXT_PUBLIC_API_URL/);
  });

  it('throws when NEXT_PUBLIC_API_URL is not a valid URL', () => {
    process.env[ENV_KEY] = 'not-a-valid-url';

    expect(() => {
      jest.isolateModules(() => {
        require('../../next.config');
      });
    }).toThrow(/NEXT_PUBLIC_API_URL/);
  });

  it('passes when NEXT_PUBLIC_API_URL is a valid URL', () => {
    process.env[ENV_KEY] = 'https://api.example.com';

    expect(() => {
      jest.isolateModules(() => {
        require('../../next.config');
      });
    }).not.toThrow();
  });
});