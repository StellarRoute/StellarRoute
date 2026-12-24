import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

import { OfframpDashboard } from './OfframpDashboard';

describe('OfframpDashboard', () => {
  it('renders the cash corridor hero and default direct path', () => {
    render(<OfframpDashboard />);
    expect(screen.getByTestId('offramp-dashboard')).toBeInTheDocument();
    expect(
      screen.getByRole('heading', { name: /stablecoin to local fiat/i }),
    ).toBeInTheDocument();
    expect(screen.getByTestId('offramp-mode-direct')).toHaveAttribute(
      'aria-checked',
      'true',
    );
  });

  it('switches to bridge mode and unlocks non-Stellar assets', async () => {
    const user = userEvent.setup();
    render(<OfframpDashboard />);

    await user.click(screen.getByTestId('offramp-mode-bridge'));
    expect(screen.getByTestId('offramp-mode-bridge')).toHaveAttribute(
      'aria-checked',
      'true',
    );

    await user.click(screen.getByTestId('offramp-asset-eth-usdc'));
    expect(screen.getByTestId('offramp-route-rail')).toHaveTextContent(
      /Bridge to Stellar/i,
    );
  });

  it('previews an indicative Naira quote after amount entry', async () => {
    const user = userEvent.setup();
    render(<OfframpDashboard />);

    await user.type(screen.getByTestId('offramp-amount'), '100');
    expect(screen.getByTestId('offramp-quote-summary')).toHaveTextContent('₦');
    expect(screen.getByTestId('offramp-quote-summary')).toHaveTextContent(
      '157,210.00',
    );
  });

  it('keeps quote preview and submit eligibility aligned with swap decimal rules', async () => {
    const user = userEvent.setup();
    render(<OfframpDashboard />);

    await user.click(screen.getByTestId('offramp-bank-search'));
    await user.click(screen.getByTestId('offramp-bank-option-044'));
    await user.type(screen.getByTestId('offramp-account-number'), '0123456789');
    await user.type(screen.getByTestId('offramp-account-name'), 'Ada Lovelace');

    const amountInput = screen.getByTestId('offramp-amount');
    const submitButton = screen.getByTestId('offramp-continue');

    // Exponent notation is rejected: no quote preview and submit disabled
    await user.type(amountInput, '1e2');
    expect(screen.queryByTestId('offramp-quote-summary')).not.toBeInTheDocument();
    expect(submitButton).toBeDisabled();

    // 7-decimal input is valid on Stellar (7 decimals): preview shown and submit enabled
    await user.clear(amountInput);
    await user.type(amountInput, ' 100.1234567 ');
    expect(screen.getByTestId('offramp-quote-summary')).toHaveTextContent('₦');
    expect(submitButton).toBeEnabled();

    // Switching to EVM (6 decimals) rejects 7-decimal input: preview cleared and submit disabled
    await user.click(screen.getByTestId('offramp-mode-bridge'));
    await user.click(screen.getByTestId('offramp-asset-eth-usdc'));
    expect(screen.queryByTestId('offramp-quote-summary')).not.toBeInTheDocument();
    expect(submitButton).toBeDisabled();

    // 6-decimal input on EVM is accepted: preview shown and submit enabled
    await user.clear(amountInput);
    await user.type(amountInput, '100.123456');
    expect(screen.getByTestId('offramp-quote-summary')).toHaveTextContent('₦');
    expect(submitButton).toBeEnabled();
  });
});
