import { describe, expect, it, vi } from 'vitest';

import {
  createFreezeShortcutHandler,
  isFreezeShortcut,
  shouldTriggerFreezeShortcut,
  type FreezeShortcutContext,
  type FreezeShortcutEvent,
} from './freeze-shortcut';

const READY: FreezeShortcutContext = {
  cardEnabled: true,
  walletConnected: true,
  isFrozen: false,
  isBusy: false,
};

function key(overrides: Partial<FreezeShortcutEvent> = {}): FreezeShortcutEvent {
  return {
    key: 'F',
    shiftKey: true,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    repeat: false,
    target: null,
    ...overrides,
  };
}

describe('isFreezeShortcut', () => {
  it('matches Shift+F', () => {
    expect(isFreezeShortcut(key())).toBe(true);
    expect(isFreezeShortcut(key({ key: 'f' }))).toBe(true);
  });

  it('rejects other keys and modifier combos', () => {
    expect(isFreezeShortcut(key({ shiftKey: false, key: 'f' }))).toBe(false);
    expect(isFreezeShortcut(key({ key: 'G' }))).toBe(false);
    expect(isFreezeShortcut(key({ ctrlKey: true }))).toBe(false);
    expect(isFreezeShortcut(key({ metaKey: true }))).toBe(false);
    expect(isFreezeShortcut(key({ altKey: true }))).toBe(false);
    expect(isFreezeShortcut(key({ repeat: true }))).toBe(false);
  });
});

describe('shouldTriggerFreezeShortcut guardrails', () => {
  it('triggers when flag on, wallet connected, card active and idle', () => {
    expect(shouldTriggerFreezeShortcut(key(), READY)).toBe(true);
  });

  it('does nothing when the card flag is off', () => {
    expect(shouldTriggerFreezeShortcut(key(), { ...READY, cardEnabled: false })).toBe(false);
  });

  it('does nothing without a connected wallet', () => {
    expect(shouldTriggerFreezeShortcut(key(), { ...READY, walletConnected: false })).toBe(false);
  });

  it('does nothing when already frozen or a tx is in flight', () => {
    expect(shouldTriggerFreezeShortcut(key(), { ...READY, isFrozen: true })).toBe(false);
    expect(shouldTriggerFreezeShortcut(key(), { ...READY, isBusy: true })).toBe(false);
  });

  it('ignores keypresses while typing in form fields', () => {
    for (const tag of ['input', 'textarea', 'select']) {
      const target = document.createElement(tag);
      expect(shouldTriggerFreezeShortcut(key({ target }), READY)).toBe(false);
    }
    const editable = { tagName: 'DIV', isContentEditable: true } as unknown as EventTarget;
    expect(shouldTriggerFreezeShortcut(key({ target: editable }), READY)).toBe(false);
  });
});

describe('createFreezeShortcutHandler', () => {
  it('calls onFreeze and prevents default for a valid shortcut', () => {
    const onFreeze = vi.fn();
    const handler = createFreezeShortcutHandler(() => READY, onFreeze);
    const event = new KeyboardEvent('keydown', { key: 'F', shiftKey: true, cancelable: true });
    handler(event);
    expect(onFreeze).toHaveBeenCalledTimes(1);
    expect(event.defaultPrevented).toBe(true);
  });

  it('reads context on every keypress', () => {
    const onFreeze = vi.fn();
    let context = { ...READY, walletConnected: false };
    const handler = createFreezeShortcutHandler(() => context, onFreeze);
    handler(new KeyboardEvent('keydown', { key: 'F', shiftKey: true }));
    expect(onFreeze).not.toHaveBeenCalled();
    context = READY;
    handler(new KeyboardEvent('keydown', { key: 'F', shiftKey: true }));
    expect(onFreeze).toHaveBeenCalledTimes(1);
  });
});
