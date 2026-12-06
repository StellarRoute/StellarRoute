'use client';

import { useEffect, useRef } from 'react';

import { CARD_ENABLED } from '@/lib/constants';
import {
  createFreezeShortcutHandler,
  type FreezeShortcutContext,
} from '@/lib/card/freeze-shortcut';

export interface CardFreezeShortcutProps {
  /** Existing freeze action, e.g. `useCardFreezeAction().freeze`. */
  onFreeze: () => void;
  walletConnected: boolean;
  isFrozen: boolean;
  isBusy: boolean;
  /** Defaults to the `CARD_ENABLED` flag. */
  cardEnabled?: boolean;
}

/**
 * CARD-57: registers a window `Shift+F` listener that calls the existing
 * freeze action. Renders nothing. When the card flag is off no listener
 * is registered.
 */
export function CardFreezeShortcut({
  onFreeze,
  walletConnected,
  isFrozen,
  isBusy,
  cardEnabled = CARD_ENABLED,
}: CardFreezeShortcutProps) {
  const contextRef = useRef<FreezeShortcutContext>({
    cardEnabled,
    walletConnected,
    isFrozen,
    isBusy,
  });
  const onFreezeRef = useRef(onFreeze);

  useEffect(() => {
    contextRef.current = { cardEnabled, walletConnected, isFrozen, isBusy };
    onFreezeRef.current = onFreeze;
  });

  useEffect(() => {
    if (!cardEnabled) return;
    const handler = createFreezeShortcutHandler(
      () => contextRef.current,
      () => onFreezeRef.current(),
    );
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [cardEnabled]);

  return null;
}
