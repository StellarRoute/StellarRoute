import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  API_NOT_CONFIGURED_MESSAGE,
  getApiBaseUrl,
  getHorizonUrl,
  normalizeApiOrigin,
} from '@/lib/network-endpoints';

const API_ENV_KEYS = [
  'NEXT_PUBLIC_API_URL',
  'NEXT_PUBLIC_API_URL_TESTNET',
  'NEXT_PUBLIC_API_URL_MAINNET',
] as const;

const ORIGINAL_NODE_ENV = process.env.NODE_ENV;

function clearApiEnv(): void {
  for (const key of API_ENV_KEYS) {
    delete process.env[key];
  }
}

afterEach(() => {
  clearApiEnv();
  process.env.NODE_ENV = ORIGINAL_NODE_ENV;
});

describe('getApiBaseUrl with configured env vars', () => {
  it('prefers the per-network URL for the selected network', () => {
    process.env.NEXT_PUBLIC_API_URL_TESTNET = 'https://api-test.example.com/api/v1';
    process.env.NEXT_PUBLIC_API_URL_MAINNET = 'https://api-main.example.com/api/v1';
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => {});

    expect(getApiBaseUrl('testnet')).toBe('https://api-test.example.com');
    expect(getApiBaseUrl('mainnet')).toBe('https://api-main.example.com');
    expect(consoleError).not.toHaveBeenCalled();
  });

  it('falls back to the shared URL when no per-network URL is set', () => {
    process.env.NEXT_PUBLIC_API_URL = 'https://api-shared.example.com/api/v1';

    expect(getApiBaseUrl('testnet')).toBe('https://api-shared.example.com');
  });

  it('returns the configured URL in production without logging an error', () => {
    process.env.NODE_ENV = 'production';
    process.env.NEXT_PUBLIC_API_URL_TESTNET = 'https://api-test.example.com';
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => {});

    expect(getApiBaseUrl('testnet')).toBe('https://api-test.example.com');
    expect(consoleError).not.toHaveBeenCalled();
  });
});

describe('getApiBaseUrl localhost default for non-production', () => {
  it('keeps the localhost default in development', () => {
    process.env.NODE_ENV = 'development';
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => {});

    expect(getApiBaseUrl('testnet')).toBe('http://localhost:8080');
    expect(consoleError).not.toHaveBeenCalled();
  });

  it('keeps the localhost default in test', () => {
    process.env.NODE_ENV = 'test';
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => {});

    expect(getApiBaseUrl('mainnet')).toBe('http://localhost:8080');
    expect(consoleError).not.toHaveBeenCalled();
  });
});

describe('getApiBaseUrl production missing env', () => {
  it('logs "API not configured" and returns the unconfigured empty origin', () => {
    process.env.NODE_ENV = 'production';
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => {});

    expect(getApiBaseUrl('testnet')).toBe('');
    expect(consoleError).toHaveBeenCalledTimes(1);

    const message = String(consoleError.mock.calls[0]?.[0] ?? '');
    expect(message).toContain(API_NOT_CONFIGURED_MESSAGE);
    expect(message).toContain('NEXT_PUBLIC_API_URL');
  });

  it('does not fall back to localhost in production', () => {
    process.env.NODE_ENV = 'production';
    vi.spyOn(console, 'error').mockImplementation(() => {});

    expect(getApiBaseUrl('mainnet')).not.toBe('http://localhost:8080');
  });
});

describe('normalizeApiOrigin', () => {
  it('strips a trailing slash and a /api/v1 suffix', () => {
    expect(normalizeApiOrigin('https://api.example.com/')).toBe(
      'https://api.example.com',
    );
    expect(normalizeApiOrigin('https://api.example.com/api/v1')).toBe(
      'https://api.example.com',
    );
    expect(normalizeApiOrigin('https://api.example.com/api/v1/')).toBe(
      'https://api.example.com',
    );
  });
});

describe('getHorizonUrl', () => {
  it('resolves the horizon host per Stellar network', () => {
    expect(getHorizonUrl('testnet')).toBe('https://horizon-testnet.stellar.org');
    expect(getHorizonUrl('mainnet')).toBe('https://horizon.stellar.org');
    expect(getHorizonUrl(null)).toBe('https://horizon-testnet.stellar.org');
  });
});
