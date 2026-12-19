import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { useVirtualWindow } from './useVirtualWindow';

function makeContainer(
  { clientHeight = 100, scrollTop = 0 }: { clientHeight?: number; scrollTop?: number } = {},
) {
  const el = document.createElement('div');
  let currentClientHeight = clientHeight;
  let currentScrollTop = scrollTop;
  Object.defineProperty(el, 'clientHeight', {
    get: () => currentClientHeight,
    configurable: true,
  });
  Object.defineProperty(el, 'scrollTop', {
    get: () => currentScrollTop,
    set: (v: number) => {
      currentScrollTop = v;
    },
    configurable: true,
  });
  document.body.appendChild(el);
  return {
    el,
    setScrollTop(value: number) {
      currentScrollTop = value;
    },
    setClientHeight(value: number) {
      currentClientHeight = value;
    },
  };
}

describe('useVirtualWindow', () => {
  const originalRAF = window.requestAnimationFrame;
  const originalCAF = window.cancelAnimationFrame;

  beforeEach(() => {
    vi.restoreAllMocks();
    // Run RAF callbacks synchronously so scroll updates are deterministic.
    window.requestAnimationFrame = ((cb: FrameRequestCallback) => {
      cb(0);
      return 1;
    }) as typeof window.requestAnimationFrame;
    window.cancelAnimationFrame = vi.fn() as typeof window.cancelAnimationFrame;
  });

  afterEach(() => {
    window.requestAnimationFrame = originalRAF;
    window.cancelAnimationFrame = originalCAF;
    document.body.innerHTML = '';
  });

  it('computes the window at the top of the list', () => {
    const { el } = makeContainer({ clientHeight: 100, scrollTop: 0 });
    const ref = { current: el };

    const { result } = renderHook(() =>
      useVirtualWindow({
        containerRef: ref,
        itemCount: 100,
        itemHeight: 20,
        overscan: 1,
        defaultViewportHeight: 100,
      }),
    );

    expect(result.current.isVirtualized).toBe(true);
    expect(result.current.totalHeight).toBe(2000);
    expect(result.current.startIndex).toBe(0);
    // viewport 100 / 20 = 5 visible + 1 overscan = 6
    expect(result.current.endIndex).toBe(6);
    expect(result.current.topSpacerHeight).toBe(0);
    expect(result.current.bottomSpacerHeight).toBe(2000 - 6 * 20);
  });

  it('computes the window in the middle of the list', () => {
    const { el, setScrollTop } = makeContainer({ clientHeight: 100, scrollTop: 0 });
    const ref = { current: el };

    const { result } = renderHook(() =>
      useVirtualWindow({
        containerRef: ref,
        itemCount: 100,
        itemHeight: 20,
        overscan: 1,
        defaultViewportHeight: 100,
      }),
    );

    act(() => {
      setScrollTop(400); // 20 items down
      el.dispatchEvent(new Event('scroll'));
    });

    // start = floor(400/20) - 1 = 19, end = ceil((400+100)/20) + 1 = 26
    expect(result.current.startIndex).toBe(19);
    expect(result.current.endIndex).toBe(26);
    expect(result.current.topSpacerHeight).toBe(19 * 20);
    expect(result.current.bottomSpacerHeight).toBe(2000 - 19 * 20 - (26 - 19) * 20);
  });

  it('clamps the window at the bottom of the list', () => {
    const { el, setScrollTop } = makeContainer({ clientHeight: 100, scrollTop: 0 });
    const ref = { current: el };

    const { result } = renderHook(() =>
      useVirtualWindow({
        containerRef: ref,
        itemCount: 50,
        itemHeight: 20,
        overscan: 2,
        defaultViewportHeight: 100,
      }),
    );

    act(() => {
      // scroll to very bottom: max scrollTop = totalHeight - viewport = 1000 - 100 = 900
      setScrollTop(900);
      el.dispatchEvent(new Event('scroll'));
    });

    // start = floor(900/20) - 2 = 43, end = min(50, ceil((900+100)/20)+2) = min(50, 52) = 50
    expect(result.current.startIndex).toBe(43);
    expect(result.current.endIndex).toBe(50);
    expect(result.current.bottomSpacerHeight).toBe(0);
    expect(result.current.topSpacerHeight).toBe(43 * 20);
  });

  it('recomputes the window when the viewport resizes', () => {
    const { el, setClientHeight } = makeContainer({ clientHeight: 100, scrollTop: 0 });
    const ref = { current: el };

    const { result } = renderHook(() =>
      useVirtualWindow({
        containerRef: ref,
        itemCount: 100,
        itemHeight: 20,
        overscan: 0,
        defaultViewportHeight: 100,
      }),
    );

    // After mount effect, measurement uses element.clientHeight (100).
    expect(result.current.endIndex).toBe(5); // 100/20

    act(() => {
      setClientHeight(200);
      window.dispatchEvent(new Event('resize'));
    });

    expect(result.current.endIndex).toBe(10); // 200/20
  });

  it('returns a non-virtualized full range when there are zero items', () => {
    const { el } = makeContainer({ clientHeight: 100, scrollTop: 0 });
    const ref = { current: el };

    const { result } = renderHook(() =>
      useVirtualWindow({
        containerRef: ref,
        itemCount: 0,
        itemHeight: 20,
        overscan: 2,
        defaultViewportHeight: 100,
      }),
    );

    expect(result.current).toEqual({
      startIndex: 0,
      endIndex: 0,
      totalHeight: 0,
      topSpacerHeight: 0,
      bottomSpacerHeight: 0,
      isVirtualized: false,
    });
  });
});
