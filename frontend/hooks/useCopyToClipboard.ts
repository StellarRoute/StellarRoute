import { useState, useCallback, useEffect, useRef } from 'react';
import { toast } from 'sonner';

const COPIED_RESET_MS = 2000;

export function useCopyToClipboard() {
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const mountedRef = useRef(true);

  const clearResetTimer = useCallback(() => {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      clearResetTimer();
    };
  }, [clearResetTimer]);

  const copy = useCallback(
    async (value: string) => {
      if (!navigator?.clipboard) {
        toast.error('Clipboard not available in this browser');
        return false;
      }
      try {
        await navigator.clipboard.writeText(value);
        if (!mountedRef.current) return true;
        clearResetTimer();
        setCopied(true);
        toast.success('Copied to clipboard');
        timerRef.current = setTimeout(() => {
          timerRef.current = null;
          if (mountedRef.current) {
            setCopied(false);
          }
        }, COPIED_RESET_MS);
        return true;
      } catch {
        toast.error('Failed to copy to clipboard');
        return false;
      }
    },
    [clearResetTimer],
  );

  return { copy, copied };
}
