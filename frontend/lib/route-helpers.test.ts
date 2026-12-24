import { describe, expect, it } from 'vitest';
import { describeTradeRoute, getAssetCode, parseSource } from './route-helpers';
import type { Asset, PathStep } from '@/types';

const native: Asset = { asset_type: 'native' };
const usdc: Asset = {
  asset_type: 'credit_alphanum4',
  asset_code: 'USDC',
  asset_issuer: 'GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN',
};
const yXLM: Asset = {
  asset_type: 'credit_alphanum12',
  asset_code: 'yXLM',
  asset_issuer: 'GARDNV3Q7YGT4AKSDF25LT32YSCCW4EV22Y2TV3I2PU2MMXJTEDL5T55',
};

function step(from: Asset, to: Asset, source: string): PathStep {
  return { from_asset: from, to_asset: to, source };
}

describe('getAssetCode', () => {
  it('returns XLM for native assets', () => {
    expect(getAssetCode(native)).toBe('XLM');
  });

  it('returns the asset code for issued assets', () => {
    expect(getAssetCode(usdc)).toBe('USDC');
    expect(getAssetCode(yXLM)).toBe('yXLM');
  });

  it('falls back to UNKNOWN when an issued asset has no code', () => {
    expect(getAssetCode({ asset_type: 'credit_alphanum4' })).toBe('UNKNOWN');
  });
});

describe('parseSource', () => {
  it('recognizes the SDEX order book', () => {
    expect(parseSource('sdex')).toEqual({ isSDEX: true });
  });

  it('parses AMM pool sources into a short pool label', () => {
    expect(parseSource('amm:ABCDEFGHIJKLMNOPQRSTUVWXYZ123456')).toEqual({
      isSDEX: false,
      poolName: 'Pool ABCDEFGH...',
    });
  });

  it('returns unknown source strings as the pool name fallback', () => {
    expect(parseSource('some-unknown-venue')).toEqual({
      isSDEX: false,
      poolName: 'some-unknown-venue',
    });
  });
});

describe('describeTradeRoute', () => {
  it('returns a friendly message when there is no route', () => {
    expect(describeTradeRoute([])).toBe('No route available.');
  });

  it('describes a single-hop SDEX route with native and issued assets', () => {
    const description = describeTradeRoute([step(native, usdc, 'sdex')]);

    expect(description).toBe(
      'Route from XLM to USDC, 1 hop. Hop 1: XLM to USDC through Stellar DEX order book.',
    );
  });

  it('describes a multi-hop route mixing SDEX and AMM venues', () => {
    const description = describeTradeRoute([
      step(native, usdc, 'sdex'),
      step(usdc, yXLM, 'amm:POOLADDRESS1234567890'),
    ]);

    expect(description).toBe(
      'Route from XLM to yXLM, 2 hops. ' +
        'Hop 1: XLM to USDC through Stellar DEX order book. ' +
        'Hop 2: USDC to yXLM through Pool POOLADDR....',
    );
  });

  it('falls back to AMM liquidity pool label for unknown source strings', () => {
    const description = describeTradeRoute([step(usdc, native, 'mystery-source')]);

    expect(description).toContain('through mystery-source');
    expect(description).toContain('Route from USDC to XLM, 1 hop.');
  });
});
