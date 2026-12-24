import { afterEach, describe, expect, it, vi } from 'vitest';

import {
  CARD_NICKNAME_STORAGE_PREFIX,
  DEFAULT_CARD_NICKNAME,
  MAX_CARD_NICKNAME_LENGTH,
  cardNicknameStorageKey,
  getCardNickname,
  loadCardNickname,
  resetCardNickname,
  sanitizeCardNickname,
  saveCardNickname,
} from './nickname';

const ADDRESS = 'GABCDEFGHIJKLMNOPQRSTUVWXYZ234567ABCDEFGHIJKLMNOPQRSTUV2';
const OTHER_ADDRESS = 'GBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB2';

afterEach(() => {
  window.localStorage.clear();
});

describe('card nickname storage', () => {
  it('uses a distinct localStorage key for each Stellar address', () => {
    expect(cardNicknameStorageKey(ADDRESS)).toBe(
      `${CARD_NICKNAME_STORAGE_PREFIX}:${ADDRESS}`
    );
    expect(cardNicknameStorageKey(` ${ADDRESS} `)).toBe(
      cardNicknameStorageKey(ADDRESS)
    );
    expect(cardNicknameStorageKey(ADDRESS)).not.toBe(
      cardNicknameStorageKey(OTHER_ADDRESS)
    );
    expect(() => cardNicknameStorageKey('  ')).toThrow(TypeError);
  });

  it('saves and loads a nickname only for its address', () => {
    expect(saveCardNickname(ADDRESS, 'Travel Card')).toBe('Travel Card');

    expect(loadCardNickname(ADDRESS)).toBe('Travel Card');
    expect(loadCardNickname(OTHER_ADDRESS)).toBeNull();
    expect(getCardNickname(OTHER_ADDRESS)).toBe(DEFAULT_CARD_NICKNAME);
  });

  it('strips HTML tags and trims the saved nickname', () => {
    expect(sanitizeCardNickname('  <b>Travel</b> <i>Card</i>  ')).toBe(
      'Travel Card'
    );
    expect(saveCardNickname(ADDRESS, '<b>Travel Card</b>')).toBe('Travel Card');
    expect(loadCardNickname(ADDRESS)).toBe('Travel Card');
  });

  it('limits nicknames to 24 characters when sanitizing and saving', () => {
    const longName = 'A'.repeat(MAX_CARD_NICKNAME_LENGTH + 10);

    expect(sanitizeCardNickname(longName)).toHaveLength(
      MAX_CARD_NICKNAME_LENGTH
    );
    expect(saveCardNickname(ADDRESS, longName)).toHaveLength(
      MAX_CARD_NICKNAME_LENGTH
    );
  });

  it('rejects whitespace-only names and resets an empty name to the default', () => {
    expect(() => saveCardNickname(ADDRESS, '   ')).toThrow(TypeError);
    expect(window.localStorage.length).toBe(0);

    saveCardNickname(ADDRESS, 'Travel');
    expect(saveCardNickname(ADDRESS, '')).toBe(DEFAULT_CARD_NICKNAME);
    expect(loadCardNickname(ADDRESS)).toBeNull();
    expect(getCardNickname(ADDRESS)).toBe(DEFAULT_CARD_NICKNAME);
  });

  it('resets only the selected address', () => {
    saveCardNickname(ADDRESS, 'Travel');
    saveCardNickname(OTHER_ADDRESS, 'Subscriptions');

    expect(resetCardNickname(ADDRESS)).toBe(DEFAULT_CARD_NICKNAME);
    expect(loadCardNickname(ADDRESS)).toBeNull();
    expect(loadCardNickname(OTHER_ADDRESS)).toBe('Subscriptions');
  });

  it('falls back to the default nickname when localStorage reads throw', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('storage blocked');
    });

    expect(loadCardNickname(ADDRESS)).toBeNull();
    expect(getCardNickname(ADDRESS)).toBe(DEFAULT_CARD_NICKNAME);

    vi.mocked(Storage.prototype.getItem).mockRestore();
  });

  it('still returns the sanitized nickname when localStorage writes throw', () => {
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('quota exceeded');
    });

    expect(saveCardNickname(ADDRESS, 'Travel Card')).toBe('Travel Card');

    vi.mocked(Storage.prototype.setItem).mockRestore();
    expect(loadCardNickname(ADDRESS)).toBeNull();
  });

  it('keeps reset working when localStorage removal throws', () => {
    saveCardNickname(ADDRESS, 'Travel');
    vi.spyOn(Storage.prototype, 'removeItem').mockImplementation(() => {
      throw new Error('storage locked');
    });

    expect(resetCardNickname(ADDRESS)).toBe(DEFAULT_CARD_NICKNAME);

    vi.mocked(Storage.prototype.removeItem).mockRestore();
    // Removal is best-effort: a throwing storage keeps the persisted value.
    expect(loadCardNickname(ADDRESS)).toBe('Travel');
  });

  it('falls back to the default nickname for an unusable address', () => {
    expect(loadCardNickname('  ')).toBeNull();
    expect(getCardNickname('  ')).toBe(DEFAULT_CARD_NICKNAME);
  });
});
