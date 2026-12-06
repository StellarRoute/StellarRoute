import { describe, it, expect, vi, afterEach } from 'vitest';
import { render, screen, fireEvent } from '@testing-library/react';
import { CARD_TOP_UP_PRESETS, CardTopUpPresets } from './CardTopUpPresets';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('CardTopUpPresets', () => {
  it('renders a chip for each default preset', () => {
    render(<CardTopUpPresets amount="" onAmountChange={vi.fn()} />);
    expect(CARD_TOP_UP_PRESETS).toEqual([25, 50, 100]);
    for (const preset of CARD_TOP_UP_PRESETS) {
      expect(
        screen.getByTestId(`card-top-up-preset-${preset}`).textContent,
      ).toBe(`${preset} USDC`);
    }
  });

  it('sets the amount field when a chip is clicked', () => {
    const onAmountChange = vi.fn();
    render(<CardTopUpPresets amount="" onAmountChange={onAmountChange} />);

    fireEvent.click(screen.getByTestId('card-top-up-preset-50'));
    expect(onAmountChange).toHaveBeenCalledTimes(1);
    expect(onAmountChange).toHaveBeenCalledWith('50');

    fireEvent.click(screen.getByTestId('card-top-up-preset-100'));
    expect(onAmountChange).toHaveBeenLastCalledWith('100');
  });

  it('marks the chip matching the current amount as pressed', () => {
    render(<CardTopUpPresets amount=" 25 " onAmountChange={vi.fn()} />);
    expect(
      screen.getByTestId('card-top-up-preset-25').getAttribute('aria-pressed'),
    ).toBe('true');
    expect(
      screen.getByTestId('card-top-up-preset-50').getAttribute('aria-pressed'),
    ).toBe('false');
  });

  it('marks no chip as pressed for an empty or custom amount', () => {
    const { rerender } = render(
      <CardTopUpPresets amount="" onAmountChange={vi.fn()} />,
    );
    expect(screen.queryAllByRole('button', { pressed: true })).toHaveLength(0);

    rerender(<CardTopUpPresets amount="42" onAmountChange={vi.fn()} />);
    expect(screen.queryAllByRole('button', { pressed: true })).toHaveLength(0);
  });

  it('disables every chip and ignores clicks when the card is frozen', () => {
    const onAmountChange = vi.fn();
    render(
      <CardTopUpPresets amount="" onAmountChange={onAmountChange} frozen />,
    );

    for (const preset of CARD_TOP_UP_PRESETS) {
      const chip = screen.getByTestId(
        `card-top-up-preset-${preset}`,
      ) as HTMLButtonElement;
      expect(chip.disabled).toBe(true);
      fireEvent.click(chip);
    }
    expect(onAmountChange).not.toHaveBeenCalled();
  });

  it('accepts custom presets', () => {
    const onAmountChange = vi.fn();
    render(
      <CardTopUpPresets
        amount=""
        onAmountChange={onAmountChange}
        presets={[10, 250]}
      />,
    );
    expect(screen.queryByTestId('card-top-up-preset-25')).toBeNull();
    fireEvent.click(screen.getByTestId('card-top-up-preset-250'));
    expect(onAmountChange).toHaveBeenCalledWith('250');
  });

  it('makes no network requests', () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch');
    render(<CardTopUpPresets amount="" onAmountChange={vi.fn()} />);
    fireEvent.click(screen.getByTestId('card-top-up-preset-25'));
    expect(fetchSpy).not.toHaveBeenCalled();
  });
});
