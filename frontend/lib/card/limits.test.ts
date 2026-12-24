import { describe, expect, it } from 'vitest';
import {
  applyUserCap,
  calculateDailySpendingProgress,
  lowerUserCapWithoutChangingHolds,
  normalizeCardLimit,
  type CardLimitApplication,
  type DailySpendingTransaction,
} from './limits';

const STROOPS_PER_USDC = 10_000_000;
const DAY_MS = 24 * 60 * 60 * 1000;

function usdcToStroops(usdc: number): number {
  return usdc * STROOPS_PER_USDC;
}

function debit(
  settledAt: string | number | Date,
  amountUsdc: number,
  overrides: Partial<DailySpendingTransaction> = {},
): DailySpendingTransaction {
  return {
    type: 'pos_debit',
    state: 'settled',
    settledAt,
    amount_stroops: usdcToStroops(amountUsdc),
    ...overrides,
  };
}

describe('normalizeCardLimit', () => {
  it('returns 0 for null, undefined, and NaN', () => {
    expect(normalizeCardLimit(null)).toBe(0);
    expect(normalizeCardLimit(undefined)).toBe(0);
    expect(normalizeCardLimit(Number.NaN)).toBe(0);
  });

  it('returns the numeric value unchanged for valid limits', () => {
    expect(normalizeCardLimit(0)).toBe(0);
    expect(normalizeCardLimit(250)).toBe(250);
    expect(normalizeCardLimit(5000)).toBe(5000);
  });

  it('coerces numeric strings to numbers', () => {
    expect(normalizeCardLimit('125' as unknown as number)).toBe(125);
  });

  it('passes negative values through without clamping', () => {
    expect(normalizeCardLimit(-25)).toBe(-25);
  });
});

describe('applyUserCap', () => {
  const base: CardLimitApplication = { programMax: 1000, userCap: 400, holds: 125 };

  it('applies a user cap up to and including the program max', () => {
    expect(applyUserCap(base, 1000)).toEqual({
      programMax: 1000,
      userCap: 1000,
      holds: 125,
    });
  });

  it('throws when the requested cap exceeds the program max', () => {
    expect(() => applyUserCap(base, 1000.01)).toThrow(
      'User cap cannot exceed the program max.',
    );
    expect(() => applyUserCap(base, 5000)).toThrow();
  });

  it('preserves the existing cap when the next cap is null or undefined', () => {
    expect(applyUserCap(base, null).userCap).toBe(400);
    expect(applyUserCap(base, undefined).userCap).toBe(400);
  });

  it('accepts a zero cap', () => {
    expect(applyUserCap(base, 0).userCap).toBe(0);
  });

  it('defaults holds to 0 when absent and keeps them otherwise', () => {
    expect(applyUserCap({ programMax: 1000, userCap: 400 }, 300).holds).toBe(0);
    expect(applyUserCap(base, 300).holds).toBe(125);
  });

  it('does not mutate the original application', () => {
    const original: CardLimitApplication = { programMax: 1000, userCap: 400, holds: 125 };
    const updated = applyUserCap(original, 200);

    expect(original.userCap).toBe(400);
    expect(updated).not.toBe(original);
    expect(updated.userCap).toBe(200);
  });
});

describe('lowerUserCapWithoutChangingHolds', () => {
  it('lowers the user cap while preserving existing holds', () => {
    const application: CardLimitApplication = {
      programMax: 1000,
      userCap: 800,
      holds: 75,
    };

    const updated = lowerUserCapWithoutChangingHolds(application, 300);

    expect(updated.userCap).toBe(300);
    expect(updated.holds).toBe(75);
    expect(application.userCap).toBe(800);
  });

  it('keeps holds at 0 when they were never set', () => {
    const application: CardLimitApplication = { programMax: 1000, userCap: 800 };
    const updated = lowerUserCapWithoutChangingHolds(application, 100);

    expect(updated.holds).toBe(0);
    expect(updated.userCap).toBe(100);
  });

  it('still rejects a cap above the program max', () => {
    const application: CardLimitApplication = {
      programMax: 500,
      userCap: 200,
      holds: 10,
    };

    expect(() => lowerUserCapWithoutChangingHolds(application, 501)).toThrow();
  });
});

describe('calculateDailySpendingProgress', () => {
  const now = new Date('2026-01-15T12:00:00.000Z').getTime();

  it('sums only settled pos_debit transactions inside the rolling 24h window', () => {
    const transactions: DailySpendingTransaction[] = [
      debit(new Date(now - 60 * 60 * 1000), 40),
      debit(new Date(now - 2 * 60 * 60 * 1000), 10),
      // Excluded: not a pos_debit (top-up deposit).
      debit(new Date(now - 60 * 60 * 1000), 500, { type: 'top_up' }),
      // Excluded: not settled yet.
      debit(new Date(now - 60 * 60 * 1000), 500, { state: 'pending' }),
      // Excluded: older than 24h.
      debit(new Date(now - DAY_MS - 1000), 500),
    ];

    const progress = calculateDailySpendingProgress(transactions, 100, now);

    expect(progress.spentUsdc).toBe(50);
    expect(progress.dailyLimitUsdc).toBe(100);
    expect(progress.percentUsed).toBe(50);
    expect(progress.color).toBe('normal');
  });

  it('includes a transaction exactly on the 24h boundary', () => {
    const progress = calculateDailySpendingProgress(
      [debit(new Date(now - DAY_MS), 50)],
      100,
      now,
    );

    expect(progress.spentUsdc).toBe(50);
    expect(progress.percentUsed).toBe(50);
  });

  it('returns a normal color below the amber threshold', () => {
    const progress = calculateDailySpendingProgress(
      [debit(now - 1000, 79.99)],
      100,
      now,
    );

    expect(progress.color).toBe('normal');
  });

  it('turns amber at the 80 percent threshold (inclusive)', () => {
    const progress = calculateDailySpendingProgress(
      [debit(now - 1000, 80)],
      100,
      now,
    );

    expect(progress.percentUsed).toBe(80);
    expect(progress.color).toBe('amber');
  });

  it('turns red at 100 percent', () => {
    const progress = calculateDailySpendingProgress(
      [debit(now - 1000, 100)],
      100,
      now,
    );

    expect(progress.percentUsed).toBe(100);
    expect(progress.color).toBe('red');
  });

  it('clamps percent and stays red when spending exceeds the limit', () => {
    const progress = calculateDailySpendingProgress(
      [debit(now - 1000, 250)],
      100,
      now,
    );

    expect(progress.spentUsdc).toBe(250);
    expect(progress.percentUsed).toBe(100);
    expect(progress.color).toBe('red');
  });

  it('normalizes a zero or negative daily limit to 0 with no utilization', () => {
    const zero = calculateDailySpendingProgress([debit(now, 25)], 0, now);
    const negative = calculateDailySpendingProgress([debit(now, 25)], -10, now);

    expect(zero.dailyLimitUsdc).toBe(0);
    expect(zero.percentUsed).toBe(0);
    expect(zero.color).toBe('normal');

    expect(negative.dailyLimitUsdc).toBe(0);
    expect(negative.percentUsed).toBe(0);
    expect(negative.color).toBe('normal');
  });

  it('returns an empty progress when there are no eligible transactions', () => {
    const progress = calculateDailySpendingProgress(
      [debit(now, 10, { state: 'failed' })],
      100,
      now,
    );

    expect(progress.spentUsdc).toBe(0);
    expect(progress.percentUsed).toBe(0);
    expect(progress.color).toBe('normal');
  });
});
