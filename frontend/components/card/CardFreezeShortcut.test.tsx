import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render } from '@testing-library/react';

import { CardFreezeShortcut } from './CardFreezeShortcut';

function pressShiftF() {
  fireEvent.keyDown(window, { key: 'F', shiftKey: true });
}

describe('CardFreezeShortcut', () => {
  it('freezes on Shift+F when flag on and wallet connected', () => {
    const onFreeze = vi.fn();
    render(<CardFreezeShortcut cardEnabled walletConnected isFrozen={false} isBusy={false} onFreeze={onFreeze} />);
    pressShiftF();
    expect(onFreeze).toHaveBeenCalledTimes(1);
  });

  it('registers no listener when the card flag is off', () => {
    const addSpy = vi.spyOn(window, 'addEventListener');
    const onFreeze = vi.fn();
    render(
      <CardFreezeShortcut cardEnabled={false} walletConnected isFrozen={false} isBusy={false} onFreeze={onFreeze} />,
    );
    pressShiftF();
    expect(onFreeze).not.toHaveBeenCalled();
    expect(addSpy.mock.calls.some(([type]) => type === 'keydown')).toBe(false);
    addSpy.mockRestore();
  });

  it('defaults to the CARD_ENABLED flag (off in tests)', () => {
    const onFreeze = vi.fn();
    render(<CardFreezeShortcut walletConnected isFrozen={false} isBusy={false} onFreeze={onFreeze} />);
    pressShiftF();
    expect(onFreeze).not.toHaveBeenCalled();
  });

  it('does nothing when the wallet is disconnected', () => {
    const onFreeze = vi.fn();
    render(<CardFreezeShortcut cardEnabled walletConnected={false} isFrozen={false} isBusy={false} onFreeze={onFreeze} />);
    pressShiftF();
    expect(onFreeze).not.toHaveBeenCalled();
  });

  it('picks up prop changes and removes the listener on unmount', () => {
    const onFreeze = vi.fn();
    const { rerender, unmount } = render(
      <CardFreezeShortcut cardEnabled walletConnected={false} isFrozen={false} isBusy={false} onFreeze={onFreeze} />,
    );
    rerender(<CardFreezeShortcut cardEnabled walletConnected isFrozen={false} isBusy={false} onFreeze={onFreeze} />);
    pressShiftF();
    expect(onFreeze).toHaveBeenCalledTimes(1);
    unmount();
    pressShiftF();
    expect(onFreeze).toHaveBeenCalledTimes(1);
  });
});
