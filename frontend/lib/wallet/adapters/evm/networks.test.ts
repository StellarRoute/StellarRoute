import { describe, expect, it } from 'vitest';
import {
  EVM_NETWORKS,
  caip2ToChainIdHex,
  chainIdHexToCaip2,
  getAddChainParams,
} from './networks';

describe('evm networks', () => {
  describe('chainIdHexToCaip2', () => {
    it('converts known mainnet/testnet hex IDs', () => {
      expect(chainIdHexToCaip2('0x1')).toBe('eip155:1');
      expect(chainIdHexToCaip2('0xaa36a7')).toBe('eip155:11155111');
      expect(chainIdHexToCaip2('0x2105')).toBe('eip155:8453');
    });

    it('accepts uppercase hex and missing 0x prefix', () => {
      expect(chainIdHexToCaip2('0xAA36A7')).toBe('eip155:11155111');
      expect(chainIdHexToCaip2('AA36A7')).toBe('eip155:11155111');
    });

    it('returns a fallback CAIP string for invalid input', () => {
      // Number.parseInt yields NaN for invalid hex; function falls back to the normalized hex.
      expect(chainIdHexToCaip2('0xZZZ')).toBe('eip155:0xZZZ');
      expect(chainIdHexToCaip2('not-hex')).toBe('eip155:0xnot-hex');
    });
  });

  describe('caip2ToChainIdHex', () => {
    it('converts Sepolia/Base/mainnet CAIP-2 to hex', () => {
      expect(caip2ToChainIdHex('eip155:11155111')).toBe('0xaa36a7');
      expect(caip2ToChainIdHex('eip155:8453')).toBe('0x2105');
      expect(caip2ToChainIdHex('eip155:1')).toBe('0x1');
    });

    it('returns null for non-eip155 or invalid input', () => {
      expect(caip2ToChainIdHex('tron:mainnet')).toBeNull();
      expect(caip2ToChainIdHex('eip155:not-a-number')).toBeNull();
      expect(caip2ToChainIdHex('' as never)).toBeNull();
    });
  });

  describe('round-trips', () => {
    it('round-trips Sepolia, Base, and mainnet', () => {
      const networks = [
        EVM_NETWORKS.ethereumMainnet,
        EVM_NETWORKS.ethereumSepolia,
        EVM_NETWORKS.baseMainnet,
      ];

      for (const network of networks) {
        const hex = caip2ToChainIdHex(network);
        expect(hex).not.toBeNull();
        expect(chainIdHexToCaip2(hex!)).toBe(network);
      }
    });
  });

  describe('getAddChainParams', () => {
    it('returns params for known networks', () => {
      expect(getAddChainParams(EVM_NETWORKS.ethereumSepolia)).toMatchObject({
        chainId: '0xaa36a7',
        chainName: 'Sepolia',
      });
      expect(getAddChainParams(EVM_NETWORKS.baseMainnet)).toMatchObject({
        chainId: '0x2105',
        chainName: 'Base',
      });
    });

    it('returns null for unknown network', () => {
      expect(getAddChainParams('eip155:999999')).toBeNull();
    });
  });
});
