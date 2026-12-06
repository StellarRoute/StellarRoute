/**
 * CARD-57: `Shift+F` keyboard shortcut that freezes the card.
 *
 * The shortcut only freezes. Unfreeze keeps its existing two-step
 * confirmation in `CardFreezeButton`, so a stray keypress can never
 * re-enable spending.
 */

export interface FreezeShortcutContext {
  /** `CARD_ENABLED` flag value. The shortcut is inert when false. */
  cardEnabled: boolean;
  /** Whether a wallet is connected. */
  walletConnected: boolean;
  /** Card is already frozen: nothing to do. */
  isFrozen: boolean;
  /** A freeze/unfreeze transaction is in flight. */
  isBusy: boolean;
}

export type FreezeShortcutEvent = Pick<
  KeyboardEvent,
  'key' | 'shiftKey' | 'ctrlKey' | 'metaKey' | 'altKey' | 'repeat' | 'target'
>;

const EDITABLE_TAGS = new Set(['INPUT', 'TEXTAREA', 'SELECT']);

function isEditableTarget(target: EventTarget | null): boolean {
  if (!target || typeof target !== 'object') return false;
  const el = target as { tagName?: unknown; isContentEditable?: unknown };
  if (el.isContentEditable === true) return true;
  return typeof el.tagName === 'string' && EDITABLE_TAGS.has(el.tagName.toUpperCase());
}

/** True when `event` is exactly Shift+F (no other modifiers, not auto-repeat). */
export function isFreezeShortcut(event: FreezeShortcutEvent): boolean {
  return (
    event.shiftKey &&
    !event.ctrlKey &&
    !event.metaKey &&
    !event.altKey &&
    !event.repeat &&
    typeof event.key === 'string' &&
    event.key.toLowerCase() === 'f'
  );
}

/** Guardrails: decides whether a keydown should trigger a freeze. */
export function shouldTriggerFreezeShortcut(
  event: FreezeShortcutEvent,
  context: FreezeShortcutContext,
): boolean {
  if (!context.cardEnabled || !context.walletConnected) return false;
  if (context.isFrozen || context.isBusy) return false;
  if (isEditableTarget(event.target)) return false;
  return isFreezeShortcut(event);
}

/**
 * Builds a `keydown` listener. `getContext` is read on every keypress so the
 * listener never acts on stale state.
 */
export function createFreezeShortcutHandler(
  getContext: () => FreezeShortcutContext,
  onFreeze: () => void,
): (event: KeyboardEvent) => void {
  return (event) => {
    if (!shouldTriggerFreezeShortcut(event, getContext())) return;
    event.preventDefault();
    onFreeze();
  };
}
