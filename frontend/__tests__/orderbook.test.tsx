import React from 'react';
import { render, screen, waitFor } from '@testing-library/react';
import { OrderbookPage } from '../app/orderbook/page';
import * as api from '../lib/api';

jest.mock('../lib/api');

const mockedApi = api as jest.Mocked<typeof api>;

const snapshot = (pair: string, bids: [string, string][], asks: [string, string][]) => ({
  pair,
  bids,
  asks,
  timestamp: Date.now(),
});

describe('OrderbookPage stale snapshot handling', () => {
  beforeEach(() => {
    jest.clearAllMocks();
  });

  it('keeps the last successful snapshot visible during a transient refresh failure and updates on recovery', async () => {
    mockedApi.fetchOrderbook
      .mockResolvedValueOnce(snapshot('XLM/USDC', [['0.10', '100']], [['0.11', '50']]))
      .mockRejectedValueOnce(new Error('network error'))
      .mockResolvedValueOnce(snapshot('XLM/USDC', [['0.12', '200']], [['0.13', '75']]));

    render(<OrderbookPage />);

    await waitFor(() => expect(screen.getByText('0.10')).toBeInTheDocument());

    // Trigger a refresh that fails; the previous snapshot must remain visible.
    await waitFor(() => expect(mockedApi.fetchOrderbook).toHaveBeenCalledTimes(2));
    expect(screen.getByText('0.10')).toBeInTheDocument();
    expect(screen.getByText('0.11')).toBeInTheDocument();

    // A later successful poll updates the visible book.
    await waitFor(() => expect(screen.getByText('0.12')).toBeInTheDocument());
    expect(screen.queryByText('0.10')).not.toBeInTheDocument();
  });

  it('never shows rows from a previous pair after switching pairs', async () => {
    mockedApi.fetchOrderbook
      .mockResolvedValueOnce(snapshot('XLM/USDC', [['0.10', '100']], [['0.11', '50']]))
      .mockResolvedValueOnce(snapshot('BTC/USDC', [['30000', '1']], [['30100', '2']]));

    render(<OrderbookPage />);

    await waitFor(() => expect(screen.getByText('0.10')).toBeInTheDocument());

    // Switch to a different pair; previous pair rows must not leak into the new view.
    const pairSelect = screen.getByRole('combobox');
    pairSelect.dispatchEvent(new Event('change', { target: { value: 'BTC/USDC' } }));

    await waitFor(() => expect(screen.getByText('30000')).toBeInTheDocument());
    expect(screen.queryByText('0.10')).not.toBeInTheDocument();
    expect(screen.queryByText('0.11')).not.toBeInTheDocument();
  });
});
