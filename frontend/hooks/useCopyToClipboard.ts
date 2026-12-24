import { useState, useCallback, useEffect, useRef } from "react";
import { toast } from "sonner";

const COPIED_FEEDBACK_MS = 2000;

export function useCopyToClipboard() {
  const [copied, setCopied] = useState(false);
  const timeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const clearTimer = useCallback(() => {
    if (timeoutRef.current !== null) {
      clearTimeout(timeoutRef.current);
      timeoutRef.current = null;
    }
  }, []);

  useEffect(() => clearTimer, [clearTimer]);

  const copy = useCallback(async (value: string) => {
    if (!navigator?.clipboard) {
      toast.error("Clipboard not available in this browser");
      return false;
    }
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
      toast.success("Copied to clipboard");
      clearTimer();
      timeoutRef.current = setTimeout(() => {
        setCopied(false);
        timeoutRef.current = null;
      }, COPIED_FEEDBACK_MS);
      return true;
    } catch {
      toast.error("Failed to copy to clipboard");
      return false;
    }
  }, [clearTimer]);

  return { copy, copied };
}
