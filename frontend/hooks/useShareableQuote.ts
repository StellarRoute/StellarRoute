import { useCallback, useMemo, useState } from 'react';
import { useRouter, useSearchParams } from 'next/navigation';

export interface ShareableQuoteParams {
  from?: string;
  to?: string;
  amount?: string;
  slippage?: string;
  side?: string;
}

const MAX_URL_LENGTH = 2048;
const STALE_THRESHOLD_MS = 60_000; // 1 minute
const STRICT_DECIMAL_PATTERN = /^\d+(?:\.\d+)?$/;

function parseStrictDecimal(raw: string): { value: string; numeric: number } | null {
  const trimmed = raw.trim();
  if (!STRICT_DECIMAL_PATTERN.test(trimmed)) {
    return null;
  }
  const numeric = Number(trimmed);
  if (!Number.isFinite(numeric)) {
    return null;
  }
  return { value: trimmed, numeric };
}

/**
 * Hook for generating and parsing shareable quote URLs
 * Validates and sanitizes URL params, detects stale quotes
 */
export function useShareableQuote() {
  const router = useRouter();
  const searchParams = useSearchParams();
  const [isStale, setIsStale] = useState(false);

  // Derive staleness from the current URL's timestamp so navigation to a
  // fresh, stale, missing, or malformed timestamp link updates the banner.
  const urlIsStale = useMemo(() => {
    const timestamp = searchParams.get('ts');
    if (!timestamp) {
      return false;
    }
    const ts = parseInt(timestamp, 10);
    if (isNaN(ts)) {
      return false;
    }
    return Date.now() - ts > STALE_THRESHOLD_MS;
  }, [searchParams]);

  const effectiveIsStale = isStale || urlIsStale;

  // Parse current URL params
  const parseParams = useCallback((): ShareableQuoteParams | null => {
    const from = searchParams.get('from');
    const to = searchParams.get('to');
    const amount = searchParams.get('amount');
    const slippage = searchParams.get('slippage');
    const side = searchParams.get('side') || searchParams.get('type');

    // Validate required params
    if (!from || !to || !amount) {
      return null;
    }

    // Strictly validate amount without stripping/rewriting malformed characters
    const parsedAmount = parseStrictDecimal(amount);
    if (!parsedAmount || parsedAmount.numeric <= 0) {
      return null;
    }

    // Strictly validate slippage if provided
    let sanitizedSlippage: string | undefined;
    if (slippage) {
      const parsedSlippage = parseStrictDecimal(slippage);
      if (
        parsedSlippage &&
        parsedSlippage.numeric >= 0 &&
        parsedSlippage.numeric <= 50
      ) {
        sanitizedSlippage = parsedSlippage.value;
      }
    }

    // Validate side
    let sanitizedSide: string | undefined;
    if (side === 'buy' || side === 'sell') {
      sanitizedSide = side;
    }

    return {
      from,
      to,
      amount: parsedAmount.value,
      slippage: sanitizedSlippage,
      side: sanitizedSide,
    };
  }, [searchParams]);

  // Generate shareable URL
  const generateShareableUrl = useCallback(
    (params: ShareableQuoteParams): string | null => {
      const { from, to, amount, slippage, side } = params;

      if (!from || !to || !amount) {
        return null;
      }

      const urlParams = new URLSearchParams();
      urlParams.set('from', from);
      urlParams.set('to', to);
      urlParams.set('amount', amount);
      if (slippage) {
        urlParams.set('slippage', slippage);
      }
      if (side) {
        urlParams.set('side', side);
      }
      urlParams.set('ts', Date.now().toString());

      const baseUrl = typeof window !== 'undefined' ? window.location.origin : '';
      const fullUrl = `${baseUrl}/swap?${urlParams.toString()}`;

      // Check URL length
      if (fullUrl.length > MAX_URL_LENGTH) {
        console.warn('Generated URL exceeds maximum length');
        return null;
      }

      return fullUrl;
    },
    []
  );

  // Apply params to current route
  const applyParams = useCallback(
    (params: ShareableQuoteParams) => {
      const { from, to, amount, slippage, side } = params;
      const urlParams = new URLSearchParams();

      if (from) urlParams.set('from', from);
      if (to) urlParams.set('to', to);
      if (amount) urlParams.set('amount', amount);
      if (slippage) urlParams.set('slippage', slippage);
      if (side) urlParams.set('side', side);
      urlParams.set('ts', Date.now().toString());

      router.push(`/swap?${urlParams.toString()}`);
    },
    [router]
  );

  // Clear params
  const clearParams = useCallback(() => {
    router.push('/swap');
    setIsStale(false);
  }, [router]);

  // Refresh quote (update timestamp)
  const refreshQuote = useCallback(() => {
    const current = parseParams();
    if (current) {
      applyParams(current);
      setIsStale(false);
    }
  }, [parseParams, applyParams]);

  return {
    parseParams,
    generateShareableUrl,
    applyParams,
    clearParams,
    refreshQuote,
    isStale: effectiveIsStale,
  };
}
