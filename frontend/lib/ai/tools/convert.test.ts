import { describe, expect, it, vi } from 'vitest';

import { previewConvert, type ConvertQuoteReader } from './convert';
import type { PriceQuote } from '../../../types/index';

function makeQuote(overrides: Partial<PriceQuote> = {}): PriceQuote {
  return {
    base_asset: { asset_type: 'native' },
    quote_asset: { asset_type: 'credit_alphanum4', asset_code: 'USDC', asset_issuer: 'GISSUER' },
    amount: '10',
    price: '0.12',
    total: '1.2',
    quote_type: 'sell',
    path: [{ from_asset: { asset_type: 'native' }, to_asset: { asset_type: 'credit_alphanum4', asset_code: 'USDC' }, price: '0.12', source: 'sdex' }],
    timestamp: 1_700_000_000_000,
    ...overrides,
  };
}

function makeReader(quote: PriceQuote = makeQuote()): ConvertQuoteReader {
  return {
    getQuote: vi.fn().mockResolvedValue({ quote }),
  };
}

describe('previewConvert', () => {
  it('returns a read-only preview for a valid convert and builds a swap handoff URL', async () => {
    const reader = makeReader();

    const result = await previewConvert(
      { fromAsset: 'XLM', toAsset: 'USDC', amount: '10' },
      reader,
    );

    expect(reader.getQuote).toHaveBeenCalledTimes(1);
    expect(reader.getQuote).toHaveBeenCalledWith('XLM', 'USDC', 10, 'sell');
    expect(result).toEqual({
      kind: 'preview',
      summary: 'Convert 10 XLM → USDC',
      amountOut: '1.2',
      venue: 'sdex',
      degraded: false,
      notice: null,
      swapHandoffUrl: '/swap?from=XLM&to=USDC&amount=10',
    });
    expect(result.swapHandoffUrl).not.toContain('/api/v1/swap/prepare');
  });

  it('marks degraded quotes and surfaces the degraded notice', async () => {
    const reader = makeReader(makeQuote({ degraded: true, path: [] }));

    const result = await previewConvert(
      { fromAsset: 'XLM', toAsset: 'USDC', amount: '5' },
      reader,
    );

    expect(result.degraded).toBe(true);
    expect(result.venue).toBe('sdex');
    expect(result.notice).toMatch(/degraded market data/i);
  });

  it('rejects unknown/empty asset input before calling the quote reader', async () => {
    const reader = makeReader();

    await expect(
      previewConvert({ fromAsset: '', toAsset: 'USDC', amount: '10' }, reader),
    ).rejects.toThrow(/fromAsset, toAsset and a positive amount are required/);
    await expect(
      previewConvert({ fromAsset: 'XLM', toAsset: '', amount: '10' }, reader),
    ).rejects.toThrow(/fromAsset, toAsset and a positive amount are required/);

    expect(reader.getQuote).not.toHaveBeenCalled();
  });

  it('rejects zero, negative, and non-numeric amounts', async () => {
    const reader = makeReader();

    await expect(
      previewConvert({ fromAsset: 'XLM', toAsset: 'USDC', amount: '0' }, reader),
    ).rejects.toThrow(/positive amount/);
    await expect(
      previewConvert({ fromAsset: 'XLM', toAsset: 'USDC', amount: '-1' }, reader),
    ).rejects.toThrow(/positive amount/);
    await expect(
      previewConvert({ fromAsset: 'XLM', toAsset: 'USDC', amount: 'abc' }, reader),
    ).rejects.toThrow(/positive amount/);

    expect(reader.getQuote).not.toHaveBeenCalled();
  });

  it('surfaces quote API errors (e.g. unknown asset) without masking them', async () => {
    const reader: ConvertQuoteReader = {
      getQuote: vi.fn().mockRejectedValue(new Error('Asset not found')),
    };

    await expect(
      previewConvert({ fromAsset: 'NOPE', toAsset: 'USDC', amount: '10' }, reader),
    ).rejects.toThrow('Asset not found');
    expect(reader.getQuote).toHaveBeenCalledWith('NOPE', 'USDC', 10, 'sell');
  });
});
