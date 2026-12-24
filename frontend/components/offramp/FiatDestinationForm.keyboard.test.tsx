import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen } from '@testing-library/react';

import { NIGERIAN_BANKS } from '@/lib/offramp/nigerian-banks';

import { FiatDestinationForm } from './FiatDestinationForm';

function ControlledBankForm({
  onBankCodeChange,
  initialBankCode = '',
}: {
  onBankCodeChange?: (code: string) => void;
  initialBankCode?: string;
}) {
  const [bankCode, setBankCode] = useState(initialBankCode);
  const [accountNumber, setAccountNumber] = useState('');
  const [accountName, setAccountName] = useState('');

  return (
    <FiatDestinationForm
      bankCode={bankCode}
      accountNumber={accountNumber}
      accountName={accountName}
      onBankCodeChange={(code) => {
        setBankCode(code);
        onBankCodeChange?.(code);
      }}
      onAccountNumberChange={setAccountNumber}
      onAccountNameChange={setAccountName}
    />
  );
}

describe('FiatDestinationForm bank search keyboard selection', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('moves through displayed banks with ArrowDown/ArrowUp and commits with Enter', () => {
    const onBankCodeChange = vi.fn();
    render(<ControlledBankForm onBankCodeChange={onBankCodeChange} />);

    const input = screen.getByTestId('offramp-bank-search');
    fireEvent.focus(input);
    expect(screen.getByTestId('offramp-bank-listbox')).toBeInTheDocument();

    // First ArrowDown highlights index 0
    fireEvent.keyDown(input, { key: 'ArrowDown' });
    expect(input).toHaveAttribute(
      'aria-activedescendant',
      `offramp-bank-option-${NIGERIAN_BANKS[0].code}`,
    );
    expect(
      screen.getByTestId(`offramp-bank-option-${NIGERIAN_BANKS[0].code}`),
    ).toHaveAttribute('data-active', 'true');

    // Second ArrowDown highlights index 1
    fireEvent.keyDown(input, { key: 'ArrowDown' });
    expect(input).toHaveAttribute(
      'aria-activedescendant',
      `offramp-bank-option-${NIGERIAN_BANKS[1].code}`,
    );

    // ArrowUp moves back to index 0
    fireEvent.keyDown(input, { key: 'ArrowUp' });
    expect(input).toHaveAttribute(
      'aria-activedescendant',
      `offramp-bank-option-${NIGERIAN_BANKS[0].code}`,
    );

    // Enter commits the highlighted bank and closes the listbox
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(onBankCodeChange).toHaveBeenCalledWith(NIGERIAN_BANKS[0].code);
    expect(input).toHaveValue(NIGERIAN_BANKS[0].name);
    expect(screen.queryByTestId('offramp-bank-listbox')).not.toBeInTheDocument();
  });

  it('dismisses the bank list on Escape without changing the selected bank', () => {
    const onBankCodeChange = vi.fn();
    render(
      <ControlledBankForm
        initialBankCode={NIGERIAN_BANKS[0].code}
        onBankCodeChange={onBankCodeChange}
      />,
    );

    const input = screen.getByTestId('offramp-bank-search');
    fireEvent.focus(input);
    expect(screen.getByTestId('offramp-bank-listbox')).toBeInTheDocument();

    fireEvent.change(input, { target: { value: 'Zenith' } });
    fireEvent.keyDown(input, { key: 'Escape' });

    expect(screen.queryByTestId('offramp-bank-listbox')).not.toBeInTheDocument();
    expect(onBankCodeChange).not.toHaveBeenCalled();
    expect(input).toHaveValue(NIGERIAN_BANKS[0].name);
  });

  it('keeps the active option valid when debounced search results shrink or become empty', () => {
    const onBankCodeChange = vi.fn();
    render(<ControlledBankForm onBankCodeChange={onBankCodeChange} />);

    const input = screen.getByTestId('offramp-bank-search');
    fireEvent.focus(input);

    // Highlight index 3 in the full bank list
    for (let i = 0; i < 4; i++) {
      fireEvent.keyDown(input, { key: 'ArrowDown' });
    }
    expect(input).toHaveAttribute(
      'aria-activedescendant',
      `offramp-bank-option-${NIGERIAN_BANKS[3].code}`,
    );

    // Narrow to a single matching bank via debounced input
    const targetBank = NIGERIAN_BANKS[NIGERIAN_BANKS.length - 1];
    fireEvent.change(input, { target: { value: targetBank.code } });
    act(() => {
      vi.advanceTimersByTime(300);
    });

    // Active option must clamp to the only remaining result and still commit cleanly
    expect(input).toHaveAttribute(
      'aria-activedescendant',
      `offramp-bank-option-${targetBank.code}`,
    );
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(onBankCodeChange).toHaveBeenCalledWith(targetBank.code);

    // Re-open and search for a non-matching query
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: 'zzzz-no-bank' } });
    act(() => {
      vi.advanceTimersByTime(300);
    });

    expect(input).not.toHaveAttribute('aria-activedescendant');
  });
});
