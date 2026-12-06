import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';

import { CardPageClient, parseCardHighlight } from './CardPageClient';

vi.mock('@/hooks/useWallet', () => ({
  useWallet: () => ({
    session: { isConnected: false, address: null, network: 'testnet', walletId: null },
  }),
}));

if (typeof global.ResizeObserver === 'undefined') {
  global.ResizeObserver = class ResizeObserver {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

describe('parseCardHighlight', () => {
  it('accepts activity', () => {
    expect(parseCardHighlight('activity')).toBe('activity');
    expect(parseCardHighlight(' Activity ')).toBe('activity');
  });

  it('ignores missing or unknown values', () => {
    expect(parseCardHighlight(null)).toBeNull();
    expect(parseCardHighlight(undefined)).toBeNull();
    expect(parseCardHighlight('')).toBeNull();
    expect(parseCardHighlight('balance')).toBeNull();
    expect(parseCardHighlight('activity-x')).toBeNull();
  });
});

describe('CardPageClient highlight deep link', () => {
  const scrollIntoView = vi.fn();

  beforeEach(() => {
    scrollIntoView.mockReset();
    Element.prototype.scrollIntoView = scrollIntoView;
    vi.stubGlobal('fetch', vi.fn(() => Promise.reject(new Error('offline'))));
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    window.history.replaceState(null, '', '/');
  });

  it('scrolls the activity section into view once for ?highlight=activity', () => {
    window.history.replaceState(null, '', '/card?highlight=activity');
    render(<CardPageClient />);
    expect(scrollIntoView).toHaveBeenCalledTimes(1);
    expect(scrollIntoView.mock.contexts[0]).toBe(screen.getByTestId('card-activity-section'));
  });

  it('does nothing for an invalid highlight value', () => {
    window.history.replaceState(null, '', '/card?highlight=nope');
    render(<CardPageClient />);
    expect(scrollIntoView).not.toHaveBeenCalled();
  });

  it('does nothing without the param', () => {
    window.history.replaceState(null, '', '/card');
    render(<CardPageClient />);
    expect(scrollIntoView).not.toHaveBeenCalled();
  });
});
