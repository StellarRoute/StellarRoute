import { renderHook, act } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { toast } from 'sonner';
import { useCopyToClipboard } from '@/hooks/useCopyToClipboard';

vi.mock('sonner', () => ({
  toast: {
    success: vi.fn(),
    error: vi.fn(),
  },
}));

describe('useCopyToClipboard (#1845)', () => {
  const writeTextMock = vi.fn<(text: string) => Promise<void>>();

  beforeEach(() => {
    vi.useFakeTimers();
    writeTextMock.mockReset();
    vi.mocked(toast.success).mockReset();
    vi.mocked(toast.error).mockReset();
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: writeTextMock },
      configurable: true,
      writable: true,
    });
  });

  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('resets copied feedback two seconds after the second copy when copying twice one second apart', async () => {
    writeTextMock.mockResolvedValue(undefined);
    const { result } = renderHook(() => useCopyToClipboard());

    await act(async () => {
      const ok = await result.current.copy('first');
      expect(ok).toBe(true);
    });
    expect(result.current.copied).toBe(true);

    // Advance 1s, then perform a second copy.
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(result.current.copied).toBe(true);

    await act(async () => {
      const ok = await result.current.copy('second');
      expect(ok).toBe(true);
    });
    expect(result.current.copied).toBe(true);

    // 1.5s after second copy (2.5s after first): first timer must NOT have cleared feedback.
    act(() => {
      vi.advanceTimersByTime(1500);
    });
    expect(result.current.copied).toBe(true);

    // 1.999s after second copy: still true.
    act(() => {
      vi.advanceTimersByTime(499);
    });
    expect(result.current.copied).toBe(true);

    // Exactly 2s after second copy: resets cleanly to false.
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(result.current.copied).toBe(false);
  });

  it('never starts a reset timer or marks copied when clipboard write rejects', async () => {
    writeTextMock.mockRejectedValue(new Error('Permission denied'));
    const { result } = renderHook(() => useCopyToClipboard());

    await act(async () => {
      const ok = await result.current.copy('secret');
      expect(ok).toBe(false);
    });

    expect(result.current.copied).toBe(false);
    expect(vi.getTimerCount()).toBe(0);
    expect(toast.error).toHaveBeenCalledWith('Failed to copy to clipboard');
    expect(toast.success).not.toHaveBeenCalled();
  });

  it('cancels the pending reset timer on unmount', async () => {
    writeTextMock.mockResolvedValue(undefined);
    const clearTimeoutSpy = vi.spyOn(globalThis, 'clearTimeout');
    const { result, unmount } = renderHook(() => useCopyToClipboard());

    await act(async () => {
      await result.current.copy('value');
    });
    expect(vi.getTimerCount()).toBe(1);

    unmount();
    expect(clearTimeoutSpy).toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(0);
  });
});
