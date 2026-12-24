import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { HistoryPageClient, recordsToCsv } from './HistoryPageClient';

const getSwapActivity = vi.fn();

vi.mock('@/hooks/useStellarRouteClient', () => ({
  useStellarRouteClient: () => ({ getSwapActivity }),
}));

vi.mock('@/hooks/useFeatureFlag', () => ({
  useFeatureFlag: () => ({ enabled: true, loading: false }),
}));

describe('HistoryPageClient', () => {
  beforeEach(() => {
    getSwapActivity.mockReset();
  });

  it('maps tx_hash to the table and CSV, not paging_token; renders historical rows without hash', async () => {
    getSwapActivity.mockResolvedValue({
      swaps: [
        {
          event_id: 'evt-1',
          paging_token: 'cursor-should-not-show',
          tx_hash: 'onchainhash1234567890',
          ledger_closed_at: '2026-01-01T00:00:00Z',
          sender: 'GADDR',
          amount_in: '10',
          source_asset: 'XLM',
          destination_asset: 'USDC',
        },
        {
          event_id: 'evt-2',
          paging_token: 'cursor-old',
          tx_hash: null,
          ledger_closed_at: '2026-01-02T00:00:00Z',
          sender: 'GADDR',
          amount_in: '5',
          source_asset: 'USDC',
          destination_asset: 'XLM',
        },
      ],
    });

    const { container } = render(<HistoryPageClient address="GADDR" />);

    await waitFor(() => {
      expect(screen.getAllByTestId('trade-row').length).toBe(2);
    });

    // tx hash is shown as link; paging token is not.
    const links = container.querySelectorAll('a[href*="stellar.expert"]');
    expect(links.length).toBe(1);
    expect(links[0].getAttribute('href')).toContain('onchainhash1234567890');
    expect(container.textContent).not.toContain('cursor-should-not-show');
    // historical record without hash still renders
    expect(screen.getByText('Unavailable')).toBeDefined();

    // CSV uses txHash field (the mapped on-chain hash), not the cursor.
    const csv = recordsToCsv([
      {
        id: 'evt-1',
        txHash: 'onchainhash1234567890',
        timestamp: new Date('2026-01-01T00:00:00Z'),
        action: 'SWAP',
        amount: '10',
        asset: 'XLM → USDC',
      },
    ]);
    expect(csv).toContain('onchainhash1234567890');
    expect(csv).not.toContain('cursor-should-not-show');

    // export button uses rendered records
    const exportBtn = screen.getByTestId('history-csv-export');
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    // URL.createObjectURL is mocked in some envs; ensure it exists
    const createObjectURL = vi.fn(() => 'blob:test');
    const revokeObjectURL = vi.fn();
    (globalThis as any).URL.createObjectURL = createObjectURL;
    (globalThis as any).URL.revokeObjectURL = revokeObjectURL;
    fireEvent.click(exportBtn);
    expect(createObjectURL).toHaveBeenCalled();
    const blobArg = createObjectURL.mock.calls[0][0] as Blob;
    const text = await blobArg.text();
    expect(text).toContain('onchainhash1234567890');
    expect(text).not.toContain('cursor-should-not-show');
    clickSpy.mockRestore();
  });
});
