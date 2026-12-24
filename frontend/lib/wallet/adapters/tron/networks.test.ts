import { describe, expect, it } from 'vitest';
import { networksMatch, normalizeTronNetwork } from './networks';

describe('tron networks', () => {
  describe('normalizeTronNetwork', () => {
    it('maps mainnet aliases', () => {
      expect(normalizeTronNetwork('mainnet')).toBe('tron:mainnet');
      expect(normalizeTronNetwork('tron:mainnet')).toBe('tron:mainnet');
      expect(normalizeTronNetwork('https://api.trongrid.io')).toBe('tron:mainnet');
    });

    it('maps nile and shasta aliases', () => {
      expect(normalizeTronNetwork('nile')).toBe('tron:nile');
      expect(normalizeTronNetwork('tron:nile')).toBe('tron:nile');
      expect(normalizeTronNetwork('https://nile.trongrid.io')).toBe('tron:nile');
      expect(normalizeTronNetwork('shasta')).toBe('tron:shasta');
      expect(normalizeTronNetwork('https://api.shasta.trongrid.io')).toBe('tron:shasta');
    });

    it('is case-insensitive and trims whitespace', () => {
      expect(normalizeTronNetwork('  NILE  ')).toBe('tron:nile');
      expect(normalizeTronNetwork('ShAsTa')).toBe('tron:shasta');
      expect(normalizeTronNetwork('MAINNET')).toBe('tron:mainnet');
    });

    it('defaults empty/unknown values predictably', () => {
      expect(normalizeTronNetwork(undefined)).toBe('tron:mainnet');
      expect(normalizeTronNetwork(null)).toBe('tron:mainnet');
      expect(normalizeTronNetwork('')).toBe('tron:mainnet');
      // Unknown label gets namespaced.
      expect(normalizeTronNetwork('customnet')).toBe('tron:customnet');
      // Unknown tron: namespace is preserved.
      expect(normalizeTronNetwork('tron:custom')).toBe('tron:custom');
    });
  });

  describe('networksMatch', () => {
    it('returns true when expected is missing', () => {
      expect(networksMatch('tron:mainnet')).toBe(true);
      expect(networksMatch('tron:nile', undefined)).toBe(true);
    });

    it('compares actual and expected network ids', () => {
      expect(networksMatch('tron:nile', 'tron:nile')).toBe(true);
      expect(networksMatch('tron:mainnet', 'tron:nile')).toBe(false);
    });
  });
});
